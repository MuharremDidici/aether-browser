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
use aether_shield::FilterUpdateResult;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use tao::window::Window;

static AUTHENTICODE_SIGNED_CACHE: OnceLock<bool> = OnceLock::new();

pub(crate) fn build_security_audit_payload_with(
    cfg: &ShieldConfig,
    vault_status: aether_core::models::VaultStatus,
    data_dir: &std::path::Path,
    ed25519_key_configured: bool,
    authenticode_signed: bool,
) -> Value {
    let mut val = json!(SecurityAuditSummary {
        csp_enforced: true,
        sandbox_enabled: true,
        context_isolation: true,
        node_integration_disabled: true,
        https_only: cfg.https_only,
        anti_fingerprint: cfg.anti_fingerprint,
        shield_enabled: cfg.enabled,
        vault_status,
    });
    if let Some(obj) = val.as_object_mut() {
        obj.insert("smartscreenEnabled".into(), json!(cfg.smartscreen_enabled));
        obj.insert(
            "strictTrackingPrevention".into(),
            json!(cfg.strict_tracking_prevention),
        );
        obj.insert(
            "strictOriginIsolation".into(),
            json!(cfg.strict_origin_isolation),
        );
        obj.insert("ed25519KeyConfigured".into(), json!(ed25519_key_configured));
        obj.insert("authenticodeSigned".into(), json!(authenticode_signed));
        obj.insert(
            "helloHardwareBacked".into(),
            json!(crate::vault_hello::is_hello_hardware_backed(data_dir)),
        );
    }
    val
}

pub(crate) fn build_security_audit_payload(
    cfg: &ShieldConfig,
    vault_status: aether_core::models::VaultStatus,
    data_dir: &std::path::Path,
) -> Value {
    let ed25519_key_configured = crate::updater::has_configured_release_signing_key(
        &crate::updater::active_release_signing_public_key(),
    );
    let authenticode_signed =
        *AUTHENTICODE_SIGNED_CACHE.get_or_init(crate::updater::is_current_exe_authenticode_signed);
    build_security_audit_payload_with(
        cfg,
        vault_status,
        data_dir,
        ed25519_key_configured,
        authenticode_signed,
    )
}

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

/// Rebuilds `ShieldEngine` from cached filter lists + `target_cfg` off-lock, persists the
/// binary snapshot, and acquires `.write()` only for the fast engine swap.
fn rebuild_shield_off_thread_and_swap(
    shield: &Arc<crate::app_runtime::SharedShield>,
    filters_dir: &std::path::Path,
    target_cfg: ShieldConfig,
) -> (
    usize,
    Vec<aether_shield::FilterListStatus>,
    String,
    aether_core::models::ShieldStats,
    ShieldConfig,
) {
    let mut compiled = aether_shield::ShieldEngine::new_empty(target_cfg.clone());
    let _ = compiled.load_cached_lists(filters_dir);
    let snapshot_bytes = compiled.serialize_engine_snapshot();
    BrowserEngine::write_shield_snapshot_bytes_sync(filters_dir, &snapshot_bytes);

    if let Ok(mut guard) = shield.write() {
        let cur = guard.config();
        if cur.custom_blocklist == target_cfg.custom_blocklist
            && cur.disabled_filter_lists == target_cfg.disabled_filter_lists
            && cur != &target_cfg
        {
            compiled.update_config(cur.clone());
        }
        *guard = compiled;
        let (total, lists) = guard.filter_lists_status();
        let js = guard.cosmetic_script("*");
        let stats = guard.stats();
        let applied = guard.config().clone();
        (total, lists, js, stats, applied)
    } else {
        let (total, lists) = compiled.filter_lists_status();
        let js = compiled.cosmetic_script("*");
        let stats = compiled.stats();
        let applied = compiled.config().clone();
        (total, lists, js, stats, applied)
    }
}

/// Compiles newly downloaded filter lists on a worker thread, persists the binary snapshot,
/// and notifies UI windows via `UserEvent::FilterListsUpdated` without blocking the UI thread
/// or holding `shield.write()` during rule compilation.
pub fn apply_downloaded_filters_and_notify(
    shield: &Arc<crate::app_runtime::SharedShield>,
    filters_dir: &std::path::Path,
    res: FilterUpdateResult,
    ipc_id: Option<String>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
) {
    let any_changed = res.any_changed;
    let (total_rules, lists, cosmetic_js, stats, snapshot_bytes) = if any_changed {
        let cfg = shield
            .read()
            .map(|s| s.config().clone())
            .unwrap_or_default();
        let mut compiled = aether_shield::ShieldEngine::new_empty(cfg.clone());
        if res.extra_rules.is_empty() {
            let _ = compiled.load_cached_lists(filters_dir);
        }
        compiled.apply_downloaded_rules(res.extra_rules, res.statuses);
        let bytes = compiled.serialize_engine_snapshot();

        if let Ok(mut guard) = shield.write() {
            let cur = guard.config();
            if cur.custom_blocklist == cfg.custom_blocklist
                && cur.disabled_filter_lists == cfg.disabled_filter_lists
                && cur != &cfg
            {
                compiled.update_config(cur.clone());
            }
            *guard = compiled;
            let (total, l) = guard.filter_lists_status();
            let js = guard.cosmetic_script("*");
            (total, l, Some(js), guard.stats(), Some(bytes))
        } else {
            let (total, l) = compiled.filter_lists_status();
            let js = compiled.cosmetic_script("*");
            (total, l, Some(js), compiled.stats(), Some(bytes))
        }
    } else if let Ok(guard) = shield.read() {
        let (total, l) = guard.filter_lists_status();
        (total, l, None, guard.stats(), None)
    } else {
        (0, Vec::new(), None, Default::default(), None)
    };
    if let Some(bytes) = snapshot_bytes {
        BrowserEngine::write_shield_snapshot_bytes_sync(filters_dir, &bytes);
    }
    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
        cosmetic_js,
        total_rules,
        lists,
        stats,
        ipc_id,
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

pub(super) fn complete_permission_deferral(
    request_id: &str,
    allow: bool,
) -> Option<webview2_hooks::ResolvedPermissionInfo> {
    webview2_hooks::resolve_pending_permission(request_id, allow)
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

/// Persists a canonicalized site permission decision to both `StorageManager` and the live `PermissionsStore`.
pub(crate) fn save_site_permission_in_stores(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    origin: &str,
    permission: &str,
    decision: &str,
) {
    let Some(canon_origin) = webview2_hooks::permissions::canonical_permission_origin(origin)
    else {
        return;
    };
    if permission.is_empty() || decision.is_empty() {
        return;
    }
    storage.set_permission(
        canon_origin.clone(),
        permission.to_string(),
        decision.to_string(),
    );
    if let Ok(mut map) = permissions_map.lock() {
        map.insert((canon_origin, permission.to_string()), decision.to_string());
    }
}

/// Handles `security:respond-permission-prompt` persistence and deferral completion using the
/// authoritative `(origin, permission, is_private)` captured at prompt creation time.
pub(crate) fn apply_permission_prompt_response_with<F>(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    request_id: &str,
    decision: &str,
    remember: bool,
    resolver: F,
) -> Value
where
    F: FnOnce(&str, bool) -> Option<webview2_hooks::ResolvedPermissionInfo>,
{
    let allow = decision.eq_ignore_ascii_case("allow");
    let normalized_decision = if allow {
        "allow"
    } else if decision.eq_ignore_ascii_case("ask") {
        "ask"
    } else {
        "deny"
    };
    let Some(info) = resolver(request_id, allow) else {
        return json!({
            "ok": false,
            "requestId": request_id,
            "error": "Invalid or expired permission request",
        });
    };
    let persisted = remember && !info.is_private;
    if persisted {
        save_site_permission_in_stores(
            storage,
            permissions_map,
            &info.origin,
            &info.permission,
            normalized_decision,
        );
    }
    json!({
        "ok": true,
        "requestId": request_id,
        "decision": normalized_decision,
        "remember": persisted,
    })
}

/// Handles `security:respond-permission-prompt` persistence and deferral completion.
pub(crate) fn apply_permission_prompt_response(
    storage: &mut StorageManager,
    permissions_map: &PermissionsStore,
    request_id: &str,
    decision: &str,
    remember: bool,
) -> Value {
    apply_permission_prompt_response_with(
        storage,
        permissions_map,
        request_id,
        decision,
        remember,
        complete_permission_deferral,
    )
}

/// Toggles a domain in `settings.shield.forgetful_domains`, syncs `ShieldEngine`, and persists settings.
pub(crate) fn toggle_forgetful_domain_and_persist(
    storage: &mut StorageManager,
    shield: &Arc<crate::app_runtime::SharedShield>,
    raw_domain: &str,
) -> (String, bool, aether_core::models::BrowserSettings) {
    let mut settings = storage.settings();
    let (domain, enabled) =
        toggle_forgetful_domain_in_list(&mut settings.shield.forgetful_domains, raw_domain);
    if !domain.is_empty() {
        if let Ok(mut sh) = shield.write() {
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
        if let Ok(guard) = self.shield.read() {
            let stats = guard.stats();
            self.emit("event:shield-stats-updated", json!(stats));
        }
    }

    fn write_shield_snapshot_bytes_sync(filters_dir: &std::path::Path, bytes: &[u8]) {
        use std::sync::LazyLock;
        static SNAPSHOT_WRITE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

        let snapshot_path = filters_dir.join(SHIELD_SNAPSHOT_FILE);
        let _lock = SNAPSHOT_WRITE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _ = aether_core::storage::write_bytes_atomic(&snapshot_path, bytes);
    }

    pub fn refresh_tab_shields_with_js(&self, cosmetic_js: &str) {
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
            webview2_hooks::refresh_tab_shield_script_with_js(wv, tid, cosmetic_js);
        }
    }

    pub fn on_filter_lists_applied_ui(&mut self, stats: &aether_core::models::ShieldStats) {
        self.shield_stats_dirty = false;
        self.last_shield_emit = Instant::now();
        self.emit("event:shield-stats-updated", json!(stats));
    }

    pub fn on_permission_prompt_requested(
        &mut self,
        request_id: &str,
        tab_id: &str,
        origin: &str,
        permission: &str,
        protocol_scheme: Option<&str>,
        target_app_name: Option<&str>,
    ) {
        let mut payload = json!({
            "requestId": request_id,
            "tabId": tab_id,
            "origin": origin,
            "permission": permission,
        });
        if let Some(obj) = payload.as_object_mut() {
            if let Some(scheme) = protocol_scheme.filter(|s| !s.is_empty()) {
                obj.insert("protocolScheme".to_string(), json!(scheme));
            }
            if let Some(app_name) = target_app_name.filter(|s| !s.is_empty()) {
                obj.insert("targetAppName".to_string(), json!(app_name));
            }
        }
        self.emit("event:permission-prompt", payload);
    }

    pub(super) fn handle_ipc_security_deferred(&mut self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "security:update-shield-config" => {
                let current_cfg = match self.shield.read() {
                    Ok(s) => s.config().clone(),
                    Err(_) => {
                        return Some(IpcReply::Immediate(
                            msg.id.clone(),
                            false,
                            json!("Shield lock poisoned"),
                        ));
                    }
                };
                let next = match parse_shield_config_update(&current_cfg, msg.args.first()) {
                    Ok(v) => v,
                    Err(e) => {
                        return Some(IpcReply::Immediate(msg.id.clone(), false, json!(e)));
                    }
                };
                let doh_changed = next.doh_provider != current_cfg.doh_provider
                    || next.doh_custom_url != current_cfg.doh_custom_url
                    || next.doh_enabled != current_cfg.doh_enabled;
                if doh_changed {
                    if let Some(ref tunnel) = self.tunnel {
                        let is_empty_custom =
                            next.doh_provider.trim().eq_ignore_ascii_case("custom")
                                && next.doh_custom_url.trim().is_empty();
                        if !is_empty_custom {
                            if let Err(err) = tunnel
                                .update_doh(next.doh_provider.clone(), next.doh_custom_url.clone())
                            {
                                return Some(IpcReply::Immediate(
                                    msg.id.clone(),
                                    false,
                                    json!(err),
                                ));
                            }
                        }
                        tunnel.set_doh_enabled(next.doh_enabled);
                    }
                }

                let tracking_changed = next.enabled != current_cfg.enabled
                    || next.block_third_party_cookies != current_cfg.block_third_party_cookies
                    || next.strict_tracking_prevention != current_cfg.strict_tracking_prevention;
                let blocklist_changed = current_cfg.custom_blocklist != next.custom_blocklist
                    || current_cfg.disabled_filter_lists != next.disabled_filter_lists;

                if !blocklist_changed {
                    let applied = self
                        .shield
                        .write()
                        .map(|mut s| s.update_config(next.clone()))
                        .unwrap_or(next);
                    webview2_hooks::resource_filter::set_shield_enabled_hint(applied.enabled);
                    if tracking_changed {
                        let block_3p = applied.enabled && applied.block_third_party_cookies;
                        let strict_tp = applied.enabled && applied.strict_tracking_prevention;
                        for wv in self.tab_webviews.values() {
                            webview2_hooks::theme_eco::update_tracking_prevention_with_strict(
                                wv, block_3p, strict_tp,
                            );
                        }
                    }
                    self.refresh_all_tab_shields();
                    let mut settings = self.storage_lock().settings();
                    settings.shield = applied.clone();
                    self.save_and_emit_settings(settings);
                    return Some(IpcReply::Immediate(msg.id.clone(), true, json!(applied)));
                }

                webview2_hooks::resource_filter::set_shield_enabled_hint(next.enabled);
                if tracking_changed {
                    let block_3p = next.enabled && next.block_third_party_cookies;
                    let strict_tp = next.enabled && next.strict_tracking_prevention;
                    for wv in self.tab_webviews.values() {
                        webview2_hooks::theme_eco::update_tracking_prevention_with_strict(
                            wv, block_3p, strict_tp,
                        );
                    }
                }
                let filters_dir = self.storage_lock().data_dir().join("filters");
                let mut settings = self.storage_lock().settings();
                settings.shield = next.clone();
                self.save_and_emit_settings(settings);

                let shield = Arc::clone(&self.shield);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                let disabled_changed =
                    current_cfg.disabled_filter_lists != next.disabled_filter_lists;
                std::thread::spawn(move || {
                    if disabled_changed {
                        let _ = aether_shield::updater::sync_disabled_filter_lists(
                            &filters_dir,
                            &next.disabled_filter_lists,
                        );
                    }
                    let (total_rules, lists, cosmetic_js, stats, applied_cfg) =
                        rebuild_shield_off_thread_and_swap(&shield, &filters_dir, next);
                    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                        cosmetic_js: Some(cosmetic_js),
                        total_rules,
                        lists,
                        stats,
                        ipc_id: None,
                    });
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!(applied_cfg),
                    });
                });
                Some(IpcReply::Deferred)
            }
            "shield:update-filter-lists" => {
                let filters_dir = self.storage_lock().data_dir().join("filters");
                let proxy_url = self.runtime.active_http_proxy_url();
                let shield = Arc::clone(&self.shield);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let res = aether_shield::update_filter_lists_with_proxy_sync(
                        &filters_dir,
                        proxy_url.as_deref(),
                    );
                    apply_downloaded_filters_and_notify(
                        &shield,
                        &filters_dir,
                        res,
                        Some(ipc_id),
                        &proxy,
                    );
                });
                Some(IpcReply::Deferred)
            }
            "shield:set-filter-list-enabled" => {
                let (id, enabled) = if let Some(obj) = msg.args.first().and_then(|v| v.as_object())
                {
                    (
                        obj.get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        obj.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                    )
                } else {
                    (
                        arg_str(&msg.args, 0),
                        msg.args.get(1).and_then(|v| v.as_bool()).unwrap_or(true),
                    )
                };
                if id.is_empty() {
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        false,
                        json!("Filter list ID is required"),
                    ));
                }
                let filters_dir = self.storage_lock().data_dir().join("filters");
                let mut settings = self.storage_lock().settings();
                if enabled {
                    settings.shield.disabled_filter_lists.retain(|x| x != &id);
                } else if !settings.shield.disabled_filter_lists.contains(&id) {
                    settings.shield.disabled_filter_lists.push(id.clone());
                }
                let target_cfg = settings.shield.clone();
                self.save_and_emit_settings(settings);

                let shield = Arc::clone(&self.shield);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let _ = aether_shield::set_filter_list_enabled(&filters_dir, &id, enabled);
                    let (total_rules, lists, cosmetic_js, stats, _) =
                        rebuild_shield_off_thread_and_swap(&shield, &filters_dir, target_cfg);
                    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                        cosmetic_js: Some(cosmetic_js),
                        total_rules,
                        lists,
                        stats,
                        ipc_id: Some(ipc_id),
                    });
                });
                Some(IpcReply::Deferred)
            }
            "shield:add-custom-filter-url" => {
                let raw_url = msg
                    .args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("url").and_then(|u| u.as_str())))
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let filters_dir = self.storage_lock().data_dir().join("filters");
                let entry = match aether_shield::register_custom_filter_url(&filters_dir, &raw_url)
                {
                    Ok(e) => e,
                    Err(err) => {
                        return Some(IpcReply::Immediate(msg.id.clone(), false, json!(err)));
                    }
                };
                let mut settings = self.storage_lock().settings();
                if !settings.shield.custom_filter_urls.contains(&entry.url) {
                    settings.shield.custom_filter_urls.push(entry.url.clone());
                }
                let target_cfg = settings.shield.clone();
                self.save_and_emit_settings(settings);

                let proxy_url = self.runtime.active_http_proxy_url();
                let shield = Arc::clone(&self.shield);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                let entry_id = entry.id;
                std::thread::spawn(move || {
                    let (total_rules, lists, cosmetic_js, stats, _) =
                        rebuild_shield_off_thread_and_swap(&shield, &filters_dir, target_cfg);
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({
                            "ok": true,
                            "id": entry_id,
                            "totalRules": total_rules,
                            "lists": lists,
                        }),
                    });
                    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                        cosmetic_js: Some(cosmetic_js),
                        total_rules,
                        lists,
                        stats,
                        ipc_id: None,
                    });
                    let res = aether_shield::update_filter_lists_with_proxy_sync(
                        &filters_dir,
                        proxy_url.as_deref(),
                    );
                    apply_downloaded_filters_and_notify(&shield, &filters_dir, res, None, &proxy);
                });
                Some(IpcReply::Deferred)
            }
            "shield:remove-custom-filter-url" => {
                let raw_url = msg
                    .args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("url").and_then(|u| u.as_str())))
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
                let target_cfg = settings.shield.clone();
                self.save_and_emit_settings(settings);

                let shield = Arc::clone(&self.shield);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let (total_rules, lists, cosmetic_js, stats, _) =
                        rebuild_shield_off_thread_and_swap(&shield, &filters_dir, target_cfg);
                    let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                        cosmetic_js: Some(cosmetic_js),
                        total_rules,
                        lists,
                        stats,
                        ipc_id: Some(ipc_id),
                    });
                });
                Some(IpcReply::Deferred)
            }
            "security:clear-browsing-data" | "privacy:clear-browsing-data" => {
                use std::sync::atomic::{AtomicUsize, Ordering};
                let opts = match msg.args.first() {
                    None | Some(Value::Null) => ClearBrowsingDataOptions::default(),
                    Some(val) => {
                        match serde_json::from_value::<ClearBrowsingDataOptions>(val.clone()) {
                            Ok(parsed) => parsed,
                            Err(e) => {
                                return Some(IpcReply::Immediate(
                                    msg.id.clone(),
                                    false,
                                    json!(format!("Invalid ClearBrowsingDataOptions payload: {e}")),
                                ));
                            }
                        }
                    }
                };

                let effective_range = opts.effective_range_ms();
                let effective_storage = opts.effective_local_storage();
                if opts.cache || opts.history {
                    crate::translator::clear_translation_cache();
                }
                if opts.history {
                    self.storage_lock().clear_history_since(effective_range);
                }
                if opts.closed_tabs {
                    self.closed_tabs.clear();
                }
                let mut download_cutoff = None;
                if opts.downloads {
                    download_cutoff = effective_range
                        .map(|ms| aether_core::models::now_millis().saturating_sub(ms));
                    let keep_download = |d: &aether_core::models::DownloadItem| {
                        d.state == "progressing"
                            || d.state == "paused"
                            || download_cutoff
                                .is_some_and(|ts| d.completed_at.unwrap_or(d.started_at) < ts)
                    };
                    let mut deleted_ids: Vec<String> = self
                        .downloads
                        .iter()
                        .filter(|d| !keep_download(d))
                        .map(|d| d.id.clone())
                        .collect();
                    self.downloads.retain(keep_download);
                    self.private_download_ids
                        .retain(|pid| self.downloads.iter().any(|d| &d.id == pid));
                    {
                        let mut storage = self.storage_lock();
                        let mut stored = storage.list_downloads();
                        for d in &stored {
                            if !keep_download(d) && !deleted_ids.iter().any(|id| id == &d.id) {
                                deleted_ids.push(d.id.clone());
                            }
                        }
                        stored.retain(keep_download);
                        storage.save_downloads(stored);
                    }
                    super::ipc_data::mark_downloads_deleted(deleted_ids);
                    self.emit("event:downloads-updated", json!(self.downloads));
                }

                if !(opts.cookies || opts.cache || effective_storage) {
                    if opts.downloads {
                        let _ = self
                            .proxy
                            .send_event(UserEvent::ClearBrowsingDataBroadcast {
                                source_window_id: self.window_id,
                                target_partition: None,
                                wipe: PendingPartitionWipe::default(),
                                cleared_downloads: true,
                                download_cutoff,
                            });
                    }
                    return Some(IpcReply::Immediate(msg.id.clone(), true, json!(true)));
                }

                let wipe = PendingPartitionWipe::granular(
                    opts.cookies,
                    opts.cache,
                    effective_storage,
                    effective_range,
                );
                let target_part = opts
                    .partition
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);

                let mut seen_parts = HashSet::new();
                let mut live_tab_ids = Vec::new();
                for tab in &self.tabs {
                    if !self.tab_webviews.contains_key(&tab.id) {
                        continue;
                    }
                    let tab_part = if tab.is_private {
                        "private:ephemeral".to_string()
                    } else {
                        self.workspace_partition(&tab.workspace_id)
                    };
                    if let Some(ref only_part) = target_part {
                        if &tab_part != only_part {
                            continue;
                        }
                    }
                    if seen_parts.insert(tab_part.clone()) {
                        let scope = webview2_hooks::security_cert::cert_scope_for_tab(
                            tab.is_private,
                            &tab_part,
                        );
                        webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope(&scope);
                        live_tab_ids.push(tab.id.clone());
                    }
                }

                if let Some(ref part) = target_part {
                    if live_tab_ids.is_empty() && !part.starts_with("private:") {
                        let scope = webview2_hooks::security_cert::cert_scope_for_tab(false, part);
                        webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope(&scope);
                        if !self.runtime.is_partition_mounted_anywhere(part) {
                            self.runtime.queue_partition_wipe(part, wipe.clone());
                            let is_full_disk_wipe = wipe.cookies
                                && wipe.cache
                                && wipe.local_storage
                                && wipe.range_ms.is_none();
                            if is_full_disk_wipe {
                                let data_dir = self.storage_lock().data_dir().to_path_buf();
                                let profile_dir = partition_profile_dir(&data_dir, part);
                                std::thread::spawn(move || {
                                    safely_remove_unmounted_partition_files(&profile_dir);
                                });
                            }
                        }
                    }
                } else {
                    webview2_hooks::security_cert::clear_all_temp_cert_bypasses();
                    let is_full_disk_wipe =
                        wipe.cookies && wipe.cache && wipe.local_storage && wipe.range_ms.is_none();
                    let data_dir = self.storage_lock().data_dir().to_path_buf();
                    let non_private_ws_ids: Vec<String> = self
                        .workspaces
                        .iter()
                        .filter(|w| !w.is_private)
                        .map(|w| w.id.clone())
                        .collect();
                    let mut dirs_to_wipe = Vec::new();
                    for ws_id in non_private_ws_ids {
                        let part = self.workspace_partition(&ws_id);
                        if !seen_parts.contains(&part)
                            && !self.runtime.is_partition_mounted_anywhere(&part)
                        {
                            self.runtime.queue_partition_wipe(&part, wipe.clone());
                            if is_full_disk_wipe && !self.mounted_partitions.contains(&part) {
                                dirs_to_wipe.push(partition_profile_dir(&data_dir, &part));
                            }
                        }
                    }
                    if !dirs_to_wipe.is_empty() {
                        std::thread::spawn(move || {
                            for profile_dir in dirs_to_wipe {
                                safely_remove_unmounted_partition_files(&profile_dir);
                            }
                        });
                    }
                }

                let _ = self
                    .proxy
                    .send_event(UserEvent::ClearBrowsingDataBroadcast {
                        source_window_id: self.window_id,
                        target_partition: target_part.clone(),
                        wipe: wipe.clone(),
                        cleared_downloads: opts.downloads,
                        download_cutoff,
                    });

                if live_tab_ids.is_empty() {
                    return Some(IpcReply::Immediate(msg.id.clone(), true, json!(true)));
                }

                let remaining = Arc::new(AtomicUsize::new(live_tab_ids.len()));
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                for tid in live_tab_ids {
                    if let Some(wv) = self.tab_webviews.get(&tid) {
                        webview2_hooks::clear_server_certificate_error_actions(wv);
                        let rem = Arc::clone(&remaining);
                        let prx = proxy.clone();
                        let id = ipc_id.clone();
                        webview2_hooks::clear_webview2_browsing_data_granular_with_done(
                            wv,
                            wipe.cookies,
                            wipe.cache,
                            wipe.local_storage,
                            wipe.range_ms,
                            move |_ok| {
                                if rem.fetch_sub(1, Ordering::AcqRel) == 1 {
                                    let _ = prx.send_event(UserEvent::ResolveIpc {
                                        id,
                                        ok: true,
                                        payload: json!(true),
                                    });
                                }
                            },
                        );
                    } else if remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id.clone(),
                            ok: true,
                            payload: json!(true),
                        });
                    }
                }
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }

    pub(super) fn handle_ipc_security(
        &mut self,
        channel: &str,
        args: &[Value],
        _window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "security:get-shield-config" => {
                let cfg = self
                    .shield
                    .read()
                    .map(|s| s.config().clone())
                    .unwrap_or_default();
                Ok(json!(cfg))
            }
            "security:set-site-override" => {
                let raw_host = arg_str(args, 0);
                let norm_host = normalize_domain_host(&raw_host);
                let existing = self
                    .shield
                    .read()
                    .ok()
                    .and_then(|sh| sh.config().site_overrides.get(&norm_host).cloned());
                let (host, parsed_override) =
                    match parse_site_override_payload(&raw_host, existing.as_ref(), args.get(1)) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    };
                let applied_cfg = if let Ok(mut sh) = self.shield.write() {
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
                let (added, cfg) = if let Ok(mut sh) = self.shield.write() {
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
                let stats = self.shield.read().map(|s| s.stats()).unwrap_or_default();
                Ok(json!(stats))
            }
            "shield:get-filter-lists" => {
                let (total_rules, lists) = self
                    .shield
                    .read()
                    .map(|s| s.filter_lists_status())
                    .unwrap_or_else(|_| (0, Vec::new()));
                Ok(json!({ "totalRules": total_rules, "lists": lists }))
            }
            "security:reset-shield-stats" => {
                if let Ok(mut sh) = self.shield.write() {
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
                let request_id = obj.get("requestId").and_then(|v| v.as_str()).unwrap_or("");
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
                    decision,
                    remember,
                ))
            }
            "security:clear-permissions" => {
                let raw_origin = args.first().and_then(|v| v.as_str());
                let canon = raw_origin
                    .filter(|s| !s.trim().is_empty())
                    .and_then(webview2_hooks::permissions::canonical_permission_origin);
                let effective = match (raw_origin, canon.as_deref()) {
                    (Some(r), Some(c)) if !r.trim().is_empty() => Some(c.to_string()),
                    (Some(r), None) if !r.trim().is_empty() => Some(r.to_string()),
                    _ => None,
                };
                self.storage_lock().clear_permissions(effective.as_deref());
                if let Ok(mut map) = self.permissions_map.lock() {
                    match effective.as_deref() {
                        Some(orig) if !orig.is_empty() => map.retain(|(o, _), _| o != orig),
                        _ => map.clear(),
                    }
                }
                Ok(Value::Null)
            }
            "security:allow-cert-bypass" => {
                let (url, explicit_tab_id, explicit_fp) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("url")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            obj.get("tabId").and_then(|v| v.as_str()).map(String::from),
                            obj.get("fingerprint")
                                .and_then(|v| v.as_str())
                                .map(String::from),
                        )
                    } else {
                        (
                            arg_str(args, 0),
                            args.get(1).and_then(|v| v.as_str()).map(String::from),
                            args.get(2).and_then(|v| v.as_str()).map(String::from),
                        )
                    };
                let target_tab_id = explicit_tab_id.or_else(|| self.active_tab_id.clone());
                let fingerprint = explicit_fp
                    .filter(|f| !f.trim().is_empty())
                    .or_else(|| {
                        target_tab_id
                            .as_deref()
                            .and_then(|tid| self.tab_certificates.get(tid))
                            .map(|c| c.fingerprint.clone())
                    })
                    .unwrap_or_default();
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
                let ok = webview2_hooks::security_cert::allow_temp_cert_bypass_scoped(
                    &scope,
                    &url,
                    &fingerprint,
                );
                Ok(json!({ "ok": ok }))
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
            "security:get-audit" => {
                let cfg = self
                    .shield
                    .read()
                    .map(|s| s.config().clone())
                    .unwrap_or_default();
                self.check_vault_auto_lock();
                let vault_status = self.vault_lock().status();
                Ok(build_security_audit_payload(
                    &cfg,
                    vault_status,
                    &self.runtime.data_dir,
                ))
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
        let sync_data_dir = self.storage_lock().data_dir().to_path_buf();
        super::ipc_sync::wipe_sync_state(&sync_data_dir);
        super::ipc_vault::wipe_vault_hello_state(&sync_data_dir);
        crate::translator::clear_translation_cache();
        self.emit(
            "event:sync-status-updated",
            json!(aether_core::sync::SyncLocalState::default().to_status(false)),
        );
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
        for wv in self.tab_webviews.values() {
            webview2_hooks::clear_server_certificate_error_actions(wv);
        }

        let priv_ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| t.is_private)
            .map(|t| t.id.clone())
            .collect();
        for pid in &priv_ids {
            self.remove_tab_webview(pid);
            if let Ok(mut sh) = self.shield.write() {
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
                self.runtime
                    .queue_partition_wipe(&part, PendingPartitionWipe::full());
                if !all_mounted.contains(&part)
                    && !self.runtime.is_partition_mounted_anywhere(&part)
                {
                    unmounted.push(part);
                }
            }
        }
        unmounted
    }

    pub fn on_clear_browsing_data_from_sibling(
        &mut self,
        target_partition: Option<&str>,
        wipe: &PendingPartitionWipe,
        cleared_downloads: bool,
        download_cutoff: Option<u64>,
    ) {
        if cleared_downloads {
            self.downloads.retain(|d| {
                d.state == "progressing"
                    || d.state == "paused"
                    || download_cutoff.is_some_and(|ts| d.completed_at.unwrap_or(d.started_at) < ts)
            });
            self.private_download_ids
                .retain(|pid| self.downloads.iter().any(|d| &d.id == pid));
            self.emit("event:downloads-updated", json!(self.downloads));
        }

        if wipe.is_empty() {
            return;
        }

        let mut cleared_parts = HashSet::new();
        for tab in &self.tabs {
            let Some(wv) = self.tab_webviews.get(&tab.id) else {
                continue;
            };
            let tab_part = if tab.is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&tab.workspace_id)
            };
            if let Some(only_part) = target_partition {
                if tab_part != only_part {
                    continue;
                }
            }
            if cleared_parts.insert(tab_part.clone()) {
                let scope =
                    webview2_hooks::security_cert::cert_scope_for_tab(tab.is_private, &tab_part);
                webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope(&scope);
                webview2_hooks::clear_server_certificate_error_actions(wv);
                webview2_hooks::clear_webview2_browsing_data_granular(
                    wv,
                    wipe.cookies,
                    wipe.cache,
                    wipe.local_storage,
                    wipe.range_ms,
                );
            }
        }

        if let Some(only_part) = target_partition {
            if !cleared_parts.contains(only_part) && self.mounted_partitions.contains(only_part) {
                self.runtime.queue_partition_wipe(only_part, wipe.clone());
            }
        } else {
            for mounted_part in &self.mounted_partitions {
                if !cleared_parts.contains(mounted_part) {
                    self.runtime
                        .queue_partition_wipe(mounted_part, wipe.clone());
                }
            }
        }
    }

    /// Returns all currently mounted workspace partition keys in this window.
    pub fn mounted_workspace_partitions(&self) -> HashSet<String> {
        self.mounted_partitions.clone()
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
            .read()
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
        build_security_audit_payload_with, parse_shield_config_update, parse_site_override_payload,
        rebuild_shield_off_thread_and_swap, try_parse_panic_burn_ipc_id,
    };
    use crate::app_runtime::SharedShield;
    use aether_core::models::{ShieldConfig, VaultStatus};
    use aether_shield::ShieldEngine;
    use serde_json::json;
    use std::sync::Arc;
    use uuid::Uuid;

    #[test]
    fn try_parse_panic_burn_ipc_id_matches_only_panic_burn_channel() {
        let valid = r#"{"id":"req-99","channel":"security:panic-burn","args":[]}"#;
        assert_eq!(
            try_parse_panic_burn_ipc_id(valid).as_deref(),
            Some("req-99")
        );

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

    #[test]
    fn security_audit_payload_reports_honest_runtime_flags() {
        let dir = std::env::temp_dir().join(format!("aether-audit-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let cfg = ShieldConfig {
            enabled: true,
            https_only: false,
            anti_fingerprint: true,
            smartscreen_enabled: false,
            strict_tracking_prevention: true,
            strict_origin_isolation: true,
            ..Default::default()
        };
        let vault_status = VaultStatus {
            initialized: true,
            unlocked: false,
            entry_count: 3,
            uses_safe_storage: false,
            auto_lock_minutes: 15,
            failed_attempts: 0,
            locked_until: None,
            hello_available: Some(true),
            hello_enabled: Some(false),
        };

        let payload = build_security_audit_payload_with(&cfg, vault_status, &dir, true, false);
        assert_eq!(payload["cspEnforced"], json!(true));
        assert_eq!(payload["sandboxEnabled"], json!(true));
        assert_eq!(payload["contextIsolation"], json!(true));
        assert_eq!(payload["nodeIntegrationDisabled"], json!(true));
        assert_eq!(payload["httpsOnly"], json!(false));
        assert_eq!(payload["antiFingerprint"], json!(true));
        assert_eq!(payload["shieldEnabled"], json!(true));
        assert_eq!(payload["smartscreenEnabled"], json!(false));
        assert_eq!(payload["strictTrackingPrevention"], json!(true));
        assert_eq!(payload["strictOriginIsolation"], json!(true));
        assert_eq!(payload["ed25519KeyConfigured"], json!(true));
        assert_eq!(payload["authenticodeSigned"], json!(false));
        assert_eq!(payload["helloHardwareBacked"], json!(false));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rebuild_shield_off_thread_and_swap_updates_engine_and_preserves_concurrent_flags() {
        let dir = std::env::temp_dir().join(format!("aether-shield-swap-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let shield = Arc::new(SharedShield::new(ShieldEngine::new_empty(
            ShieldConfig::default(),
        )));

        let target = ShieldConfig {
            custom_blocklist: vec!["||ads.invalid^".to_string()],
            ..Default::default()
        };
        let (total, _lists, _js, _stats, applied) =
            rebuild_shield_off_thread_and_swap(&shield, &dir, target);
        assert!(total > 0);
        assert_eq!(applied.custom_blocklist, vec!["||ads.invalid^".to_string()]);
        assert_eq!(
            shield.read().unwrap().config().custom_blocklist,
            vec!["||ads.invalid^".to_string()]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
