use super::{arg_str, BrowserEngine, IpcMessage, IpcReply, PendingPasswordPrompt};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, VaultBreachEntry, VaultBreachReport, VaultEntry, APP_VERSION,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;
use uuid::Uuid;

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

impl BrowserEngine {
    pub(super) fn build_autofill_state_payload(&mut self, tab_id: Option<&str>) -> Value {
        self.vault.check_auto_lock(now_millis());
        let status = self.vault.status();
        let target_tab = tab_id
            .or(self.active_tab_id.as_deref())
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .cloned();

        let Some(tab) = target_tab else {
            return json!({
                "tabId": Value::Null,
                "origin": Value::Null,
                "hasForm": false,
                "locked": !status.unlocked,
                "initialized": status.initialized,
                "hasAnyEntries": status.entry_count > 0,
                "entries": [],
                "autoFilled": false,
                "showPicker": false,
            });
        };

        let origin = extract_origin_strict(&tab.url);
        let has_form = self.password_form_tabs.contains(&tab.id);
        let entries = if status.unlocked && !tab.is_private {
            if let Some(ref orig) = origin {
                self.vault.list(Some(orig))
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        json!({
            "tabId": tab.id,
            "origin": origin,
            "hasForm": has_form,
            "locked": !status.unlocked,
            "initialized": status.initialized,
            "hasAnyEntries": status.entry_count > 0,
            "entries": entries,
            "autoFilled": false,
            "showPicker": false,
        })
    }

    /// Checks idle auto-lock; when transitioning unlocked -> locked, clears pending prompts
    /// and notifies the Chrome UI so its lock badge stays synced even when the Vault tab is closed.
    pub fn check_vault_auto_lock(&mut self) -> bool {
        if self.vault.check_auto_lock(now_millis()) {
            self.clear_pending_password_prompt();
            self.emit_autofill_state_for_active_tab(false);
            self.emit("event:vault-status", json!(self.vault.status()));
            true
        } else {
            false
        }
    }

    pub fn emit_autofill_state_for_active_tab(&mut self, auto_fill_if_single: bool) {
        let active_id = self.active_tab_id.clone();
        let mut payload = self.build_autofill_state_payload(active_id.as_deref());
        if auto_fill_if_single {
            if let Some(ref active_id) = active_id {
                if self.password_form_tabs.contains(active_id) {
                    if let Some(tab) = self.tabs.iter().find(|t| &t.id == active_id).cloned() {
                        if !tab.is_private && self.vault.is_unlocked() {
                            if let Some(orig) = extract_origin_strict(&tab.url) {
                                let matches = self.vault.list(Some(&orig));
                                if matches.len() == 1 {
                                    if let (Some(entry), Some(wv)) = (
                                        self.vault.get(&matches[0].id),
                                        self.tab_webviews.get(active_id),
                                    ) {
                                        webview2_hooks::fill_credentials_in_tab(
                                            wv,
                                            &entry.username,
                                            &entry.password,
                                        );
                                        if let Some(obj) = payload.as_object_mut() {
                                            obj.insert("autoFilled".into(), json!(true));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.emit("event:vault-autofill-state", payload);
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
        self.vault.check_auto_lock(now_millis());
        let status = self.vault.status();

        let (entries, auto_filled) = if status.unlocked && !tab.is_private {
            let list = self.vault.list(Some(&origin));
            let mut filled = false;
            if list.len() == 1 {
                if let (Some(entry), Some(wv)) =
                    (self.vault.get(&list[0].id), self.tab_webviews.get(&tab_id))
                {
                    if focused {
                        webview2_hooks::fill_credentials_in_tab_if_empty(
                            wv,
                            &entry.username,
                            &entry.password,
                        );
                    } else {
                        webview2_hooks::fill_credentials_in_tab(
                            wv,
                            &entry.username,
                            &entry.password,
                        );
                        filled = true;
                    }
                }
            }
            (list, filled)
        } else {
            (Vec::new(), false)
        };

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
                    "autoFilled": auto_filled,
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
        password: String,
    ) {
        if password.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        if tab.is_private {
            return;
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return;
        };
        if tab_origin != origin && !aether_vault::origins_match(&origin, &tab_origin) {
            return;
        }

        self.vault.check_auto_lock(now_millis());
        let status = self.vault.status();

        let (mode, existing_id) = if status.unlocked {
            let existing: Vec<(String, String, String)> = self
                .vault
                .list(Some(&origin))
                .into_iter()
                .filter_map(|sum| {
                    self.vault
                        .get(&sum.id)
                        .map(|e| (e.id, e.username, e.password))
                })
                .collect();
            let Some((m, ex_id)) = classify_password_prompt(&existing, &username, &password) else {
                return;
            };
            (m, ex_id)
        } else {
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
            "vault:check-breaches" => {
                self.check_vault_auto_lock();
                self.vault.touch(now_millis());

                let hashes = match self.vault.entry_password_sha1_hashes() {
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

                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let agent = ureq::AgentBuilder::new()
                        .timeout(Duration::from_secs(10))
                        .build();
                    let report = run_hibp_breach_check_with_fetcher(hashes, |prefix| {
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
                Ok(json!(self.vault.status()))
            }
            "vault:setup" => match self.vault.setup(&arg_str(args, 0)) {
                Ok(res) => {
                    if res {
                        self.emit_autofill_state_for_active_tab(true);
                    }
                    Ok(json!(res))
                }
                Err(e) => Err(e),
            },
            "vault:unlock" => match self.vault.unlock(&arg_str(args, 0)) {
                Ok(res) => {
                    if res {
                        self.emit_autofill_state_for_active_tab(true);
                    }
                    Ok(json!(res))
                }
                Err(e) => Err(e),
            },
            "vault:lock" => {
                self.vault.lock();
                self.clear_pending_password_prompt();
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
                        self.vault.set_auto_lock_minutes(minutes);
                        let mut s = self.storage.settings();
                        if s.vault_auto_lock_minutes != minutes {
                            s.vault_auto_lock_minutes = minutes;
                            let saved = self.storage.update_settings(s);
                            self.emit("event:settings-updated", json!(saved));
                        }
                        self.check_vault_auto_lock();
                        Ok(json!(self.vault.status()))
                    }
                    Err(e) => Err(e),
                }
            }
            "vault:change-master-password" => {
                let cur = arg_str(args, 0);
                let next = arg_str(args, 1);
                match self.vault.change_master_password(&cur, &next) {
                    Ok(()) => Ok(json!({ "ok": true })),
                    Err(err) => Ok(json!({ "ok": false, "error": err })),
                }
            }
            "vault:list" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                let origin = args.first().and_then(|v| v.as_str());
                Ok(json!(self.vault.list(origin)))
            }
            "vault:get" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                Ok(json!(self.vault.get(&arg_str(args, 0))))
            }
            "vault:save" | "vault:update" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let now = now_millis();
                let entry = VaultEntry {
                    id: obj
                        .get("id")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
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
                    password: obj
                        .get("password")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .into(),
                    notes: obj.get("notes").and_then(|v| v.as_str()).map(String::from),
                    created_at: now,
                    updated_at: now,
                    last_used_at: None,
                    totp_secret: obj
                        .get("totpSecret")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(String::from),
                    password_updated_at: obj
                        .get("passwordUpdatedAt")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(now),
                };
                self.vault.save(entry).map(|saved| {
                    self.emit_autofill_state_for_active_tab(false);
                    json!(saved)
                })
            }
            "vault:delete" => self.vault.delete(&arg_str(args, 0)).map(|res| {
                self.emit_autofill_state_for_active_tab(false);
                json!(res)
            }),
            "vault:commit-prompt" => self.commit_password_prompt(args),
            "vault:dismiss-prompt" => {
                self.pending_password_prompt = None;
                self.emit("event:vault-password-prompt", Value::Null);
                Ok(Value::Null)
            }
            "vault:fill-tab" => Ok(self.fill_vault_tab(args)),
            "vault:autofill-state" => {
                let tab_id = args
                    .first()
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                Ok(self.build_autofill_state_payload(tab_id))
            }
            "vault:totp" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                let id = arg_str(args, 0);
                let now_secs = now_millis() / 1000;
                match self.vault.entry_totp(&id, now_secs) {
                    Ok(code) => Ok(json!(code)),
                    Err(_) => Ok(Value::Null),
                }
            }
            "vault:health" => {
                self.vault.check_auto_lock(now_millis());
                self.vault.touch(now_millis());
                let report = self.vault.analyze_health();
                let totp_enabled = report
                    .total_entries
                    .saturating_sub(report.missing_totp_count);
                let mut val = json!(report);
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("totpEnabledCount".into(), json!(totp_enabled));
                }
                Ok(val)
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
                Ok(json!(
                    self.vault
                        .generate_password(len, upper, lower, numbers, symbols)
                ))
            }
            _ => return None,
        };
        Some(res)
    }

    fn commit_password_prompt(&mut self, args: &[Value]) -> Result<Value, String> {
        self.vault.check_auto_lock(now_millis());
        if !self.vault.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let prompt_id = arg_str(args, 0);
        let Some(prompt) = self.pending_password_prompt.take() else {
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

        let existing_pairs: Vec<(String, String, String)> = self
            .vault
            .list(Some(&prompt.origin))
            .into_iter()
            .filter_map(|s| self.vault.get(&s.id).map(|e| (e.id, e.username, e.password)))
            .collect();

        let classification =
            classify_password_prompt(&existing_pairs, &final_username, &prompt.password);

        let Some((action, target_existing_id)) = classification else {
            self.emit("event:vault-password-prompt", Value::Null);
            return Ok(json!({ "ok": true, "action": "unchanged" }));
        };

        let now = now_millis();
        let entry = if action == "update" {
            if let Some(ex) = target_existing_id
                .as_deref()
                .and_then(|id| self.vault.get(id))
            {
                VaultEntry {
                    id: ex.id,
                    title: if final_title.is_empty() {
                        ex.title
                    } else {
                        final_title
                    },
                    origin: ex.origin,
                    username: if final_username.is_empty() {
                        ex.username
                    } else {
                        final_username
                    },
                    password: prompt.password.clone(),
                    notes: ex.notes,
                    created_at: ex.created_at,
                    updated_at: now,
                    last_used_at: ex.last_used_at,
                    totp_secret: ex.totp_secret,
                    password_updated_at: now,
                }
            } else {
                VaultEntry {
                    id: Uuid::new_v4().to_string(),
                    title: final_title,
                    origin: prompt.origin.clone(),
                    username: final_username,
                    password: prompt.password.clone(),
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
                password: prompt.password.clone(),
                notes: None,
                created_at: now,
                updated_at: now,
                last_used_at: None,
                totp_secret: None,
                password_updated_at: now,
            }
        };

        let saved = self.vault.save(entry)?;
        self.emit("event:vault-password-prompt", Value::Null);
        self.emit_autofill_state_for_active_tab(false);
        Ok(json!({
            "ok": true,
            "action": if action == "update" { "updated" } else { "saved" },
            "entry": saved,
        }))
    }

    fn fill_vault_tab(&mut self, args: &[Value]) -> Value {
        self.vault.check_auto_lock(now_millis());
        self.vault.touch(now_millis());
        if !self.vault.is_unlocked() {
            return json!({ "ok": false });
        }
        let tab_id = arg_str(args, 0);
        let target_tab_id = if tab_id.is_empty() {
            self.active_tab_id.clone().unwrap_or_default()
        } else {
            tab_id
        };
        let entry_id = arg_str(args, 1);
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            return json!({ "ok": false });
        };
        if tab.is_private {
            return json!({ "ok": false });
        }
        let Some(tab_origin) = extract_origin_strict(&tab.url) else {
            return json!({ "ok": false });
        };
        let Some(entry) = self.vault.get(&entry_id) else {
            return json!({ "ok": false });
        };
        if !aether_vault::origins_match(&entry.origin, &tab_origin) {
            return json!({ "ok": false });
        }
        if let Some(wv) = self.tab_webviews.get(&target_tab_id) {
            webview2_hooks::fill_credentials_in_tab(wv, &entry.username, &entry.password);
            return json!({ "ok": true });
        }
        json!({ "ok": false })
    }
}
