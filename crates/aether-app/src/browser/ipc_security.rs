use super::{
    arg_str, merge_json_object_patch, normalize_domain_host, partition_profile_dir,
    queue_partition_wipe, safely_remove_unmounted_partition_files, BrowserEngine, IpcMessage,
    IpcReply, PendingPartitionWipe, COALESCE_WINDOW, SHIELD_SNAPSHOT_FILE,
};
use crate::events::UserEvent;
use crate::webview2_hooks::{self, PermissionsStore};
use aether_core::models::{
    ClearBrowsingDataOptions, SecurityAuditSummary, ShieldConfig, SitePermissionRecord,
    SiteShieldOverride, SplitViewState,
};
use aether_core::storage::StorageManager;
use aether_shield::{FilterListStatus, ShieldEngine};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tao::window::Window;

/// Extracts the IPC request `id` if `raw` invokes `"security:panic-burn"`, so `WindowManagerState`
/// can coordinate panic burn across ALL open windows before wiping partition directories.
pub fn try_parse_panic_burn_ipc_id(raw: &str) -> Option<String> {
    let msg = serde_json::from_str::<IpcMessage>(raw).ok()?;
    if msg.channel == "security:panic-burn" {
        Some(msg.id)
    } else {
        None
    }
}

/// Spawns bounded background removal of unmounted non-private workspace partition directories.
pub fn spawn_unmounted_partition_wipes(data_dir: &std::path::Path, partitions: &[String]) {
    if partitions.is_empty() {
        return;
    }
    let dirs_to_wipe: Vec<std::path::PathBuf> = partitions
        .iter()
        .map(|part| partition_profile_dir(data_dir, part))
        .collect();
    std::thread::spawn(move || {
        for profile_dir in dirs_to_wipe {
            safely_remove_unmounted_partition_files(&profile_dir);
        }
    });
}

pub fn parse_shield_config_update(
    current: &ShieldConfig,
    patch: Option<&Value>,
) -> Result<ShieldConfig, String> {
    let mut cur = serde_json::to_value(current).unwrap_or(json!({}));
    merge_json_object_patch(&mut cur, patch, "ShieldConfig")?;
    serde_json::from_value::<ShieldConfig>(cur)
        .map_err(|e| format!("Invalid ShieldConfig payload: {e}"))
}

/// Normalizes `raw_host` via `normalize_domain_host` and builds/merges an optional `SiteShieldOverride`.
pub(crate) fn parse_site_override_payload(
    raw_host: &str,
    existing: Option<&SiteShieldOverride>,
    override_arg: Option<&Value>,
) -> Result<(String, Option<SiteShieldOverride>), String> {
    let host = normalize_domain_host(raw_host);
    if host.is_empty() {
        return Err("Invalid host for site override".into());
    }
    let parsed_override = match override_arg {
        None | Some(Value::Null) => None,
        Some(val) => {
            if !val.is_object() {
                return Err("Invalid SiteShieldOverride payload: expected JSON object".into());
            }
            let base = existing
                .cloned()
                .unwrap_or_else(|| SiteShieldOverride::for_host(&host));
            let mut merged = serde_json::to_value(base).unwrap_or(json!({}));
            merge_json_object_patch(&mut merged, Some(val), "SiteShieldOverride")?;
            if let Some(dst) = merged.as_object_mut() {
                dst.insert("host".into(), json!(host));
            }
            let ov = serde_json::from_value::<SiteShieldOverride>(merged)
                .map_err(|e| format!("Invalid SiteShieldOverride payload: {e}"))?;
            Some(ov)
        }
    };
    Ok((host, parsed_override))
}

pub(super) fn complete_permission_deferral(request_id: &str, allow: bool) {
    let _ = webview2_hooks::resolve_pending_permission(request_id, allow);
}

/// Toggles a normalized domain in `list` and returns `(normalized_domain, enabled)`.
pub(crate) fn toggle_forgetful_domain_in_list(
    list: &mut Vec<String>,
    raw_domain: &str,
) -> (String, bool) {
    let domain = normalize_domain_host(raw_domain);
    if domain.is_empty() {
        return (String::new(), false);
    }
    let existed = list.iter().any(|d| normalize_domain_host(d) == domain);
    if existed {
        list.retain(|d| normalize_domain_host(d) != domain);
        (domain, false)
    } else {
        list.push(domain.clone());
        (domain, true)
    }
}

/// Persists a site permission decision to both `StorageManager` and the live `PermissionsStore`.
pub(crate) fn save_site_permission_in_stores(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    origin: &str,
    permission: &str,
    decision: &str,
) {
    if origin.is_empty() || permission.is_empty() || decision.is_empty() {
        return;
    }
    storage.set_permission(origin.to_string(), permission.to_string(), decision.to_string());
    if let Ok(mut map) = permissions_map.lock() {
        map.insert((origin.to_string(), permission.to_string()), decision.to_string());
    }
}

/// Handles `security:respond-permission-prompt` persistence and deferral completion.
pub(crate) fn apply_permission_prompt_response(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    request_id: &str,
    origin: &str,
    permission: &str,
    decision: &str,
    remember: bool,
) -> Value {
    let allow = decision.eq_ignore_ascii_case("allow");
    let normalized_decision = if allow {
        "allow"
    } else if decision.eq_ignore_ascii_case("ask") {
        "ask"
    } else {
        "deny"
    };
    if remember {
        save_site_permission_in_stores(storage, permissions_map, origin, permission, normalized_decision);
    }
    complete_permission_deferral(request_id, allow);
    json!({
        "ok": true,
        "requestId": request_id,
        "decision": normalized_decision,
        "remember": remember,
    })
}

/// Toggles a domain in `settings.shield.forgetful_domains`, syncs `ShieldEngine`, and persists settings.
pub(crate) fn toggle_forgetful_domain_and_persist(
    storage: &mut StorageManager,
    shield: &Arc<Mutex<ShieldEngine>>,
    raw_domain: &str,
) -> (String, bool, aether_core::models::BrowserSettings) {
    let mut settings = storage.settings();
    let (domain, enabled) =
        toggle_forgetful_domain_in_list(&mut settings.shield.forgetful_domains, raw_domain);
    if !domain.is_empty() {
        if let Ok(mut sh) = shield.lock() {
            let mut cfg = sh.config().clone();
            cfg.forgetful_domains = settings.shield.forgetful_domains.clone();
            sh.update_config(cfg);
        }
        let saved = storage.update_settings(settings);
        (domain, enabled, saved)
    } else {
        (domain, false, settings)
    }
}

impl BrowserEngine {
    pub fn on_shield_blocked_request(
        &mut self,
        tab_id: String,
        url: String,
        resource_type: String,
        category: String,
        rule_matched: String,
        timestamp: u64,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.blocked_count = Some(tab.blocked_count.unwrap_or(0) + 1);
            self.emit_tabs_throttled();
        }
        if self.last_blocked_emit.elapsed() >= COALESCE_WINDOW {
            self.last_blocked_emit = Instant::now();
            self.emit(
                "event:shield-blocked-request",
                json!({
                    "tabId": tab_id,
                    "url": url,
                    "resourceType": resource_type,
                    "category": category,
                    "ruleMatched": rule_matched,
                    "timestamp": timestamp,
                }),
            );
        }
    }

    pub fn on_shield_stats_changed(&mut self) {
        if self.last_shield_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_shield_stats_now();
        } else {
            self.shield_stats_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    pub fn emit_shield_stats_now(&mut self) {
        self.shield_stats_dirty = false;
        self.last_shield_emit = Instant::now();
        if let Ok(guard) = self.shield.lock() {
            let stats = guard.stats();
            self.emit("event:shield-stats-updated", json!(stats));
        }
    }

    pub(super) fn save_shield_snapshot_bg(&self) {
        use std::sync::LazyLock;
        static SNAPSHOT_WRITE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

        let snapshot_path = self
            .storage_lock()
            .data_dir()
            .join("filters")
            .join(SHIELD_SNAPSHOT_FILE);
        if let Ok(guard) = self.shield.lock() {
            let bytes = guard.serialize_engine_snapshot();
            std::thread::spawn(move || {
                let _lock = SNAPSHOT_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let _ = aether_core::storage::write_bytes_atomic(&snapshot_path, &bytes);
            });
        }
    }

    pub fn on_filter_lists_updated(
        &mut self,
        rules: Vec<String>,
        statuses: Vec<FilterListStatus>,
        any_changed: bool,
        ipc_id: Option<String>,
    ) {
        let (total_rules, lists) = if let Ok(mut guard) = self.shield.lock() {
            if any_changed {
                guard.apply_downloaded_rules(rules, statuses);
                let cosmetic_js = guard.cosmetic_script("*");
                for (tid, wv) in &self.tab_webviews {
                    if self
                        .tabs
                        .iter()
                        .find(|t| &t.id == tid)
                        .map(|t| t.is_hibernated || t.is_suspended)
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    webview2_hooks::refresh_tab_shield_script_with_js(wv, tid, &cosmetic_js);
                }
            }
            guard.filter_lists_status()
        } else {
            (0, Vec::new())
        };
        if any_changed {
            self.save_shield_snapshot_bg();
            self.emit_shield_stats_now();
        }
        if let Some(id) = ipc_id {
            let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                id,
                ok: true,
                payload: json!({
                    "ok": true,
                    "totalRules": total_rules,
                    "lists": lists,
                }),
            });
        }
    }

    pub fn on_permission_prompt_requested(
        &mut self,
        request_id: &str,
        tab_id: &str,
        origin: &str,
        permission: &str,
    ) {
        self.emit(
            "event:permission-prompt",
            json!({
                "requestId": request_id,
                "tabId": tab_id,
                "origin": origin,
                "permission": permission,
            }),
        );
    }

    fn clear_or_queue_single_partition(&mut self, part: &str, wipe: PendingPartitionWipe) {
        if wipe.is_empty() || part.trim().is_empty() {
            return;
        }
        let mut cleared = false;
        for tab in &self.tabs {
            let Some(wv) = self.tab_webviews.get(&tab.id) else {
                continue;
            };
            let tab_part = if tab.is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&tab.workspace_id)
            };
            if tab_part == part {
                if wipe.full_burn {
                    webview2_hooks::clear_webview2_browsing_data(wv);
                } else {
                    webview2_hooks::clear_webview2_browsing_data_granular(
                        wv,
                        wipe.cookies,
                        wipe.cache,
                        wipe.local_storage,
                        wipe.range_ms,
                    );
                }
                cleared = true;
                break;
            }
        }
        if !cleared && !part.starts_with("private:") {
            queue_partition_wipe(&mut self.pending_partition_wipes, part, wipe.clone());
            let is_full_disk_wipe = wipe.full_burn
                || (wipe.cookies && wipe.cache && wipe.local_storage && wipe.range_ms.is_none());
            if is_full_disk_wipe {
                let data_dir = self.storage_lock().data_dir().to_path_buf();
                let profile_dir = partition_profile_dir(&data_dir, part);
                std::thread::spawn(move || {
                    safely_remove_unmounted_partition_files(&profile_dir);
                });
            }
        }
    }

    pub(super) fn handle_ipc_security_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        if msg.channel == "shield:update-filter-lists" {
            let filters_dir = self.storage_lock().data_dir().join("filters");
            let proxy_url = self.runtime.active_http_proxy_url();
            let proxy = self.proxy.clone();
            let ipc_id = msg.id.clone();
            std::thread::spawn(move || {
                let res = aether_shield::update_filter_lists_with_proxy_sync(
                    &filters_dir,
                    proxy_url.as_deref(),
                );
                let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                    rules: res.extra_rules,
                    statuses: res.statuses,
                    any_changed: res.any_changed,
                    ipc_id: Some(ipc_id),
                });
            });
            return Some(IpcReply::Deferred);
        }
        None
    }

    pub(super) fn handle_ipc_security(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "security:get-shield-config" => {
                let cfg = self
                    .shield
                    .lock()
                    .map(|s| s.config().clone())
                    .unwrap_or_default();
                Ok(json!(cfg))
            }
            "security:update-shield-config" => {
                let current_cfg = match self.shield.lock() {
                    Ok(s) => s.config().clone(),
                    Err(_) => return Some(Err("Shield lock poisoned".to_string())),
                };
                match parse_shield_config_update(&current_cfg, args.first()) {
                    Ok(next) => {
                        let doh_changed = next.doh_provider != current_cfg.doh_provider
                            || next.doh_custom_url != current_cfg.doh_custom_url
                            || next.doh_enabled != current_cfg.doh_enabled;
                        if doh_changed {
                            if let Some(ref tunnel) = self.tunnel {
                                let is_empty_custom = next
                                    .doh_provider
                                    .trim()
                                    .eq_ignore_ascii_case("custom")
                                    && next.doh_custom_url.trim().is_empty();
                                if !is_empty_custom {
                                    if let Err(err) = tunnel.update_doh(
                                        next.doh_provider.clone(),
                                        next.doh_custom_url.clone(),
                                    ) {
                                        return Some(Err(err));
                                    }
                                }
                                tunnel.set_doh_enabled(next.doh_enabled);
                            }
                        }
                        let applied = self
                            .shield
                            .lock()
                            .map(|mut s| s.update_config(next.clone()))
                            .unwrap_or(next);
                        webview2_hooks::resource_filter::set_shield_enabled_hint(applied.enabled);
                        self.refresh_all_tab_shields();
                        let mut settings = self.storage_lock().settings();
                        settings.shield = applied.clone();
                        self.save_and_emit_settings(settings);
                        Ok(json!(applied))
                    }
                    Err(e) => Err(e),
                }
            }
            "security:set-site-override" => {
                let raw_host = arg_str(args, 0);
                let norm_host = normalize_domain_host(&raw_host);
                let existing = self
                    .shield
                    .lock()
                    .ok()
                    .and_then(|sh| sh.config().site_overrides.get(&norm_host).cloned());
                let (host, parsed_override) =
                    match parse_site_override_payload(&raw_host, existing.as_ref(), args.get(1)) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    };
                let applied_cfg = if let Ok(mut sh) = self.shield.lock() {
                    match parsed_override {
                        None => {
                            sh.remove_site_override(&host);
                        }
                        Some(ov) => {
                            sh.set_site_override(ov);
                        }
                    }
                    sh.config().clone()
                } else {
                    return Some(Err("Shield lock poisoned".to_string()));
                };
                self.refresh_all_tab_shields();
                let mut settings = self.storage_lock().settings();
                settings.shield = applied_cfg.clone();
                self.save_and_emit_settings(settings);
                Ok(json!(applied_cfg))
            }
            "security:toggle-whitelist" => {
                let origin = arg_str(args, 0);
                let (added, cfg) = if let Ok(mut sh) = self.shield.lock() {
                    let added = sh.toggle_whitelist(&origin);
                    (added, sh.config().clone())
                } else {
                    (false, self.storage_lock().settings().shield)
                };
                self.refresh_all_tab_shields();
                let mut settings = self.storage_lock().settings();
                settings.shield = cfg;
                self.save_and_emit_settings(settings);
                Ok(json!(added))
            }
            "security:toggle-forgetful-domain" => {
                let raw_domain = args
                    .first()
                    .and_then(|v| {
                        v.get("domain")
                            .and_then(|d| d.as_str())
                            .or_else(|| v.as_str())
                    })
                    .unwrap_or("");
                let (domain, enabled, safe_saved) = {
                    let mut storage = self.storage_lock();
                    let (d, en, saved) =
                        toggle_forgetful_domain_and_persist(&mut storage, &self.shield, raw_domain);
                    let safe = Self::redact_settings_with_key_status(&storage, &saved);
                    (d, en, safe)
                };
                if !domain.is_empty() {
                    if enabled {
                        self.storage_lock().delete_history_matching_domain(&domain);
                        let forgetful = self
                            .storage_lock()
                            .settings_ref()
                            .shield
                            .forgetful_domains
                            .clone();
                        self.closed_tabs
                            .retain(|c| !super::forgetful::is_url_forgetful(&c.url, &forgetful));
                        self.persist_session();
                    }
                    self.emit("event:settings-updated", json!(&safe_saved));
                }
                Ok(json!({
                    "domain": domain,
                    "enabled": enabled,
                    "forgetfulDomains": safe_saved.shield.forgetful_domains,
                }))
            }
            "security:get-shield-stats" => {
                let stats = self.shield.lock().map(|s| s.stats()).unwrap_or_default();
                Ok(json!(stats))
            }
            "shield:get-filter-lists" => {
                let (total_rules, lists) = self
                    .shield
                    .lock()
                    .map(|s| s.filter_lists_status())
                    .unwrap_or_else(|_| (0, Vec::new()));
                Ok(json!({ "totalRules": total_rules, "lists": lists }))
            }
            "shield:set-filter-list-enabled" => {
                let (id, enabled) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        obj.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                    )
                } else {
                    (
                        arg_str(args, 0),
                        args.get(1).and_then(|v| v.as_bool()).unwrap_or(true),
                    )
                };
                if id.is_empty() {
                    return Some(Err("Filter list ID is required".to_string()));
                }
                let filters_dir = self.storage_lock().data_dir().join("filters");
                let _ = aether_shield::set_filter_list_enabled(&filters_dir, &id, enabled);
                let (total_rules, lists) = if let Ok(mut sh) = self.shield.lock() {
                    sh.load_cached_lists(&filters_dir);
                    sh.filter_lists_status()
                } else {
                    (0, Vec::new())
                };
                let mut settings = self.storage_lock().settings();
                if enabled {
                    settings.shield.disabled_filter_lists.retain(|x| x != &id);
                } else if !settings.shield.disabled_filter_lists.contains(&id) {
                    settings.shield.disabled_filter_lists.push(id.clone());
                }
                if let Ok(mut sh) = self.shield.lock() {
                    sh.update_config(settings.shield.clone());
                }
                self.save_and_emit_settings(settings);
                self.refresh_all_tab_shields();
                self.save_shield_snapshot_bg();
                self.emit_shield_stats_now();
                Ok(json!({ "ok": true, "totalRules": total_rules, "lists": lists }))
            }
            "shield:add-custom-filter-url" => {
                let raw_url = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("url").and_then(|u| u.as_str()))
                    })
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let filters_dir = self.storage_lock().data_dir().join("filters");
                let entry = match aether_shield::register_custom_filter_url(&filters_dir, &raw_url)
                {
                    Ok(e) => e,
                    Err(err) => return Some(Err(err)),
                };
                let mut settings = self.storage_lock().settings();
                if !settings.shield.custom_filter_urls.contains(&entry.url) {
                    settings.shield.custom_filter_urls.push(entry.url.clone());
                }
                if let Ok(mut sh) = self.shield.lock() {
                    sh.update_config(settings.shield.clone());
                }
                self.save_and_emit_settings(settings);
                let (total_rules, lists) = if let Ok(mut sh) = self.shield.lock() {
                    sh.load_cached_lists(&filters_dir);
                    sh.filter_lists_status()
                } else {
                    (0, Vec::new())
                };
                self.save_shield_snapshot_bg();
                // Kick off non-blocking background refresh so newly added custom URL downloads rules
                let proxy_url = self.runtime.active_http_proxy_url();
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let res = aether_shield::update_filter_lists_with_proxy_sync(
                        &filters_dir,
                        proxy_url.as_deref(),
                    );
                    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                        rules: res.extra_rules,
                        statuses: res.statuses,
                        any_changed: res.any_changed,
                        ipc_id: None,
                    });
                });
                Ok(json!({ "ok": true, "id": entry.id, "totalRules": total_rules, "lists": lists }))
            }
            "shield:remove-custom-filter-url" => {
                let raw_url = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("url").and_then(|u| u.as_str()))
                    })
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let filters_dir = self.storage_lock().data_dir().join("filters");
                let _ = aether_shield::unregister_custom_filter_url(&filters_dir, &raw_url);
                let mut settings = self.storage_lock().settings();
                settings.shield.custom_filter_urls.retain(|u| u != &raw_url);
                let id_to_remove = aether_shield::custom_list_id_for_url(&raw_url);
                settings
                    .shield
                    .disabled_filter_lists
                    .retain(|id| id != &id_to_remove);
                if let Ok(mut sh) = self.shield.lock() {
                    sh.update_config(settings.shield.clone());
                }
                self.save_and_emit_settings(settings);
                let (total_rules, lists) = if let Ok(mut sh) = self.shield.lock() {
                    sh.load_cached_lists(&filters_dir);
                    sh.filter_lists_status()
                } else {
                    (0, Vec::new())
                };
                self.refresh_all_tab_shields();
                self.save_shield_snapshot_bg();
                self.emit_shield_stats_now();
                Ok(json!({ "ok": true, "totalRules": total_rules, "lists": lists }))
            }
            "security:reset-shield-stats" => {
                if let Ok(mut sh) = self.shield.lock() {
                    sh.reset_stats();
                }
                self.emit_shield_stats_now();
                Ok(Value::Null)
            }
            "security:get-site-info" => {
                let url = arg_str(args, 0);
                let tab_id = args.get(1).and_then(|v| v.as_str());
                Ok(json!(self.site_security_with_permissions(&url, tab_id)))
            }
            "security:get-permissions" => {
                let origin = args.first().and_then(|v| v.as_str());
                let list: Vec<SitePermissionRecord> = self
                    .storage_lock()
                    .list_permissions(origin)
                    .into_iter()
                    .map(|p| SitePermissionRecord {
                        origin: p.origin,
                        permission: p.permission,
                        decision: p.setting,
                        updated_at: p.updated_at,
                    })
                    .collect();
                Ok(json!(list))
            }
            "security:set-permission" => {
                let origin = arg_str(args, 0);
                let permission = arg_str(args, 1);
                let decision = arg_str(args, 2);
                let mut storage = self.storage_lock();
                save_site_permission_in_stores(
                    &mut storage,
                    &self.permissions_map,
                    &origin,
                    &permission,
                    &decision,
                );
                Ok(Value::Null)
            }
            "security:respond-permission-prompt" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let request_id = obj
                    .get("requestId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let origin = obj.get("origin").and_then(|v| v.as_str()).unwrap_or("");
                let permission = obj
                    .get("permission")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let decision = obj
                    .get("decision")
                    .and_then(|v| v.as_str())
                    .unwrap_or("deny");
                let remember = obj
                    .get("remember")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mut storage = self.storage_lock();
                Ok(apply_permission_prompt_response(
                    &mut storage,
                    &self.permissions_map,
                    request_id,
                    origin,
                    permission,
                    decision,
                    remember,
                ))
            }
            "security:clear-permissions" => {
                let origin = args.first().and_then(|v| v.as_str());
                self.storage_lock().clear_permissions(origin);
                if let Ok(mut map) = self.permissions_map.lock() {
                    match origin {
                        Some(orig) if !orig.is_empty() => map.retain(|(o, _), _| o != orig),
                        _ => map.clear(),
                    }
                }
                Ok(Value::Null)
            }
            "security:allow-cert-bypass" => {
                let (url, explicit_tab_id) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("url")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            obj.get("tabId")
                                .and_then(|v| v.as_str())
                                .map(String::from),
                        )
                    } else {
                        (
                            arg_str(args, 0),
                            args.get(1).and_then(|v| v.as_str()).map(String::from),
                        )
                    };
                let target_tab_id = explicit_tab_id.or_else(|| self.active_tab_id.clone());
                let scope = if let Some(tab) = target_tab_id
                    .as_deref()
                    .and_then(|tid| self.tabs.iter().find(|t| t.id == tid))
                {
                    let part = self.workspace_partition(&tab.workspace_id);
                    webview2_hooks::security_cert::cert_scope_for_tab(tab.is_private, &part)
                } else {
                    let active_ws_private = self
                        .workspaces
                        .iter()
                        .find(|w| w.id == self.active_workspace_id)
                        .map(|w| w.is_private)
                        .unwrap_or(false);
                    let part = self.workspace_partition(&self.active_workspace_id);
                    webview2_hooks::security_cert::cert_scope_for_tab(active_ws_private, &part)
                };
                let ok =
                    webview2_hooks::security_cert::allow_temp_cert_bypass_scoped(&scope, &url);
                Ok(json!({ "ok": ok }))
            }
            "security:clear-browsing-data" | "privacy:clear-browsing-data" => {
                let opts = match args.first() {
                    None | Some(Value::Null) => ClearBrowsingDataOptions::default(),
                    Some(val) => match serde_json::from_value::<ClearBrowsingDataOptions>(val.clone())
                    {
                        Ok(parsed) => parsed,
                        Err(e) => {
                            return Some(Err(format!(
                                "Invalid ClearBrowsingDataOptions payload: {e}"
                            )));
                        }
                    },
                };

                let effective_range = opts.effective_range_ms();
                let effective_storage = opts.effective_local_storage();
                if opts.history {
                    self.storage_lock().clear_history_since(effective_range);
                }
                if opts.closed_tabs {
                    self.closed_tabs.clear();
                }
                if opts.downloads {
                    self.downloads
                        .retain(|d| d.state == "progressing" || d.state == "paused");
                    self.storage_lock().clear_completed_downloads();
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                if opts.cookies || opts.cache || effective_storage {
                    let wipe = PendingPartitionWipe::granular(
                        opts.cookies,
                        opts.cache,
                        effective_storage,
                        effective_range,
                    );
                    if let Some(part) = opts
                        .partition
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.clear_or_queue_single_partition(part, wipe);
                    } else {
                        self.clear_or_queue_all_workspaces(wipe);
                    }
                }
                Ok(json!(true))
            }
            "security:clear-site-data" => {
                let raw_origin = arg_str(args, 0);
                let Some(canonical_origin) = super::ipc_vault::extract_origin_strict(&raw_origin)
                else {
                    return Some(Ok(json!(false)));
                };
                let target_part = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| self.workspace_partition(&self.active_workspace_id));

                let mut dispatched = false;
                for tab in &self.tabs {
                    let Some(wv) = self.tab_webviews.get(&tab.id) else {
                        continue;
                    };
                    let tab_part = if tab.is_private {
                        "private:ephemeral".to_string()
                    } else {
                        self.workspace_partition(&tab.workspace_id)
                    };
                    if tab_part == target_part {
                        let _ = webview2_hooks::clear_origin_storage_cdp(wv, &canonical_origin);
                        dispatched = true;
                        break;
                    }
                }
                if !dispatched && !target_part.starts_with("private:") {
                    let data_dir = self.storage_lock().data_dir().to_path_buf();
                    super::forgetful::enqueue_pending_origin_burns(
                        &data_dir,
                        &[super::forgetful::PendingOriginBurn {
                            partition: target_part,
                            origin: canonical_origin,
                        }],
                    );
                }
                Ok(json!(true))
            }
            "security:panic-burn" => {
                let vault_status = {
                    let mut vault = self.vault_lock();
                    vault.lock();
                    vault.status()
                };
                webview2_hooks::security_cert::clear_all_temp_cert_bypasses();
                webview2_hooks::cancel_all_downloads();
                {
                    let mut storage = self.storage_lock();
                    storage.clear_history_since(None);
                    storage.save_downloads(Vec::new());
                    storage.clear_permissions(None);
                }
                if let Ok(mut map) = self.permissions_map.lock() {
                    map.clear();
                }

                let cleared = self.panic_burn_window_phase1(window, &json!(vault_status));
                let mounted: HashSet<String> = self.workspace_contexts.keys().cloned().collect();
                let unmounted = self.queue_panic_burn_for_unmounted(&cleared, &mounted);
                let data_dir = self.storage_lock().data_dir().to_path_buf();
                spawn_unmounted_partition_wipes(&data_dir, &unmounted);
                self.panic_burn_window_phase2(window);
                self.persist_session_now();
                Ok(json!({ "ok": true }))
            }
            "security:get-audit" => {
                let cfg = self
                    .shield
                    .lock()
                    .map(|s| s.config().clone())
                    .unwrap_or_default();
                self.check_vault_auto_lock();
                let vault_status = self.vault_lock().status();
                Ok(json!(SecurityAuditSummary {
                    csp_enforced: true,
                    sandbox_enabled: true,
                    context_isolation: true,
                    node_integration_disabled: true,
                    https_only: cfg.https_only,
                    anti_fingerprint: cfg.anti_fingerprint,
                    shield_enabled: cfg.enabled,
                    vault_status,
                }))
            }
            _ => return None,
        };
        Some(res)
    }

    /// Phase 1 of panic burn for a single window: clears local tabs/webviews/metadata,
    /// closes private WebView2 controllers, and clears live workspace WebViews without
    /// spawning on-disk partition deletion yet. Returns the set of partitions cleared live.
    pub fn panic_burn_window_phase1(
        &mut self,
        window: &Window,
        vault_status_json: &Value,
    ) -> HashSet<String> {
        self.exit_html_fullscreen_if_active(window);
        self.emit("event:vault-status", vault_status_json.clone());
        self.clear_pending_password_prompt();
        self.password_form_tabs.clear();
        self.tab_nav_history.clear();
        self.pending_allowed_local_files.clear();

        for dl in &self.downloads {
            if dl.state == "progressing" || dl.state == "paused" {
                let _ = webview2_hooks::cancel_download(&dl.id);
            }
        }
        super::ipc_data::mark_downloads_deleted(self.downloads.iter().map(|d| d.id.clone()));
        self.downloads.clear();
        self.private_download_ids.clear();
        self.closed_tabs.clear();

        if self.split_view.enabled
            || self.split_view.left_tab_id.is_some()
            || self.split_view.right_tab_id.is_some()
        {
            self.split_view = SplitViewState::default();
            self.emit("event:split-view-updated", json!(self.split_view));
        }

        let cleared_partitions =
            self.clear_or_queue_all_workspaces_inner(PendingPartitionWipe::full(), true);

        let priv_ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| t.is_private)
            .map(|t| t.id.clone())
            .collect();
        for pid in &priv_ids {
            self.remove_tab_webview(pid);
            if let Ok(mut sh) = self.shield.lock() {
                sh.prune_tab(pid);
            }
        }
        self.tabs.retain(|t| !t.is_private);
        self.wipe_private_context_if_empty_with_mode(true);
        cleared_partitions
    }

    /// Queues `PendingPartitionWipe::full()` for every non-private workspace partition not in
    /// `all_cleared` and returns the subset of those partitions not mounted in any window's
    /// `workspace_contexts` (`all_mounted`).
    pub fn queue_panic_burn_for_unmounted(
        &mut self,
        all_cleared: &HashSet<String>,
        all_mounted: &HashSet<String>,
    ) -> Vec<String> {
        let non_private_ws_ids: Vec<String> = self
            .workspaces
            .iter()
            .filter(|w| !w.is_private)
            .map(|w| w.id.clone())
            .collect();
        let mut unmounted = Vec::new();
        for ws_id in non_private_ws_ids {
            let part = self.workspace_partition(&ws_id);
            if !all_cleared.contains(&part) {
                queue_partition_wipe(
                    &mut self.pending_partition_wipes,
                    &part,
                    PendingPartitionWipe::full(),
                );
                if !all_mounted.contains(&part) {
                    unmounted.push(part);
                }
            }
        }
        unmounted
    }

    /// Returns all currently mounted workspace partition keys in this window.
    pub fn mounted_workspace_partitions(&self) -> HashSet<String> {
        self.workspace_contexts.keys().cloned().collect()
    }

    /// Phase 2 of panic burn for a single window: guarantees a non-private workspace & active tab
    /// and syncs Chrome UI state after all windows' partitions have been cleared.
    pub fn panic_burn_window_phase2(&mut self, window: &Window) {
        let prev_ws = self.active_workspace_id.clone();
        let default_non_private_ws = self
            .workspaces
            .iter()
            .find(|w| !w.is_private)
            .map(|w| w.id.clone())
            .unwrap_or_else(|| "ws-default".into());
        let active_ws_is_private = self
            .workspaces
            .iter()
            .find(|w| w.id == self.active_workspace_id)
            .map(|w| w.is_private)
            .unwrap_or(false);

        if self.tabs.is_empty() {
            self.active_workspace_id = default_non_private_ws;
            self.sync_scheduled_themes_if_changed();
            self.create_tab(
                None,
                Some(self.active_workspace_id.clone()),
                None,
                true,
                false,
                Some(false),
                None,
                window,
            );
        } else {
            let active_missing = self
                .active_tab_id
                .as_deref()
                .map(|id| !self.tabs.iter().any(|t| t.id == id))
                .unwrap_or(true);
            if active_missing || active_ws_is_private {
                if active_ws_is_private {
                    self.active_workspace_id = default_non_private_ws;
                }
                if let Some(next) = self
                    .tabs
                    .iter()
                    .find(|t| t.workspace_id == self.active_workspace_id)
                    .or_else(|| self.tabs.first())
                    .map(|t| t.id.clone())
                {
                    self.activate_tab(&next, window);
                }
            } else {
                self.layout_webviews(window);
                self.emit_tabs_now();
            }
        }

        if self.active_workspace_id != prev_ws {
            self.sync_scheduled_themes_if_changed();
            self.emit_workspaces_updated();
        }
        self.emit_autofill_state_for_active_tab(false);
        self.emit("event:downloads-updated", json!(self.downloads));
    }

    pub(super) fn site_security_with_permissions(
        &self,
        url: &str,
        tab_id: Option<&str>,
    ) -> aether_core::models::SiteSecurityInfo {
        let cert = tab_id
            .and_then(|id| self.tab_certificates.get(id))
            .cloned()
            .filter(|_| url.starts_with("https://"));
        let mut info = self
            .shield
            .lock()
            .map(|s| s.site_security_info_with_cert(url, tab_id, cert))
            .unwrap_or_else(|_| aether_core::models::SiteSecurityInfo::from_url(url));
        info.permissions = self
            .storage_lock()
            .list_permissions(Some(&info.origin))
            .into_iter()
            .map(|p| SitePermissionRecord {
                origin: p.origin,
                permission: p.permission,
                decision: p.setting,
                updated_at: p.updated_at,
            })
            .collect();
        info
    }
}

#[cfg(test)]
mod tests {
    use super::{
        parse_shield_config_update, parse_site_override_payload, try_parse_panic_burn_ipc_id,
    };
    use aether_core::models::ShieldConfig;
    use serde_json::json;

    #[test]
    fn try_parse_panic_burn_ipc_id_matches_only_panic_burn_channel() {
        let valid = r#"{"id":"req-99","channel":"security:panic-burn","args":[]}"#;
        assert_eq!(try_parse_panic_burn_ipc_id(valid).as_deref(), Some("req-99"));

        let other = r#"{"id":"req-100","channel":"security:get-audit","args":[]}"#;
        assert_eq!(try_parse_panic_burn_ipc_id(other), None);
        assert_eq!(try_parse_panic_burn_ipc_id("not json"), None);
    }

    #[test]
    fn parse_shield_config_and_site_override_validate_inputs() {
        let base = ShieldConfig::default();
        let updated = parse_shield_config_update(
            &base,
            Some(&json!({ "httpsOnly": true, "blockTrackers": false })),
        )
        .expect("valid shield patch");
        assert!(updated.https_only);
        assert!(!updated.block_trackers);

        assert!(parse_shield_config_update(&base, Some(&json!("bad"))).is_err());

        let (host, ov) = parse_site_override_payload(
            "HTTPS://Sub.Example.COM:8443/path",
            None,
            Some(&json!({ "blockAds": false })),
        )
        .expect("valid override");
        assert_eq!(host, "sub.example.com");
        assert!(!ov.unwrap().block_ads);
        assert!(parse_site_override_payload("   ", None, None).is_err());
    }
}
