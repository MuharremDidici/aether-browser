//! Shield events, off-thread filter rebuilds, tracking prevention, and shield IPC handlers.

use super::super::{
    arg_str, normalize_domain_host, BrowserEngine, IpcMessage, IpcReply, COALESCE_WINDOW,
    SHIELD_SNAPSHOT_FILE,
};
use super::helpers::{
    apply_downloaded_filters_and_notify, parse_shield_config_update, parse_site_override_payload,
    rebuild_shield_off_thread_and_swap,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::ShieldConfig;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Instant;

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
        if self.session.coalesce.last_blocked_emit.elapsed() >= COALESCE_WINDOW {
            self.session.coalesce.last_blocked_emit = Instant::now();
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
        if self.session.coalesce.last_shield_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_shield_stats_now();
        } else {
            self.session.coalesce.shield_stats_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    pub fn emit_shield_stats_now(&mut self) {
        self.session.coalesce.shield_stats_dirty = false;
        self.session.coalesce.last_shield_emit = Instant::now();
        if let Ok(guard) = self.shield.read() {
            let stats = guard.stats();
            self.emit("event:shield-stats-updated", json!(stats));
        }
    }

    pub(super) fn write_shield_snapshot_bytes_sync(filters_dir: &std::path::Path, bytes: &[u8]) {
        use std::sync::LazyLock;
        static SNAPSHOT_WRITE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

        let snapshot_path = filters_dir.join(SHIELD_SNAPSHOT_FILE);
        let _lock = SNAPSHOT_WRITE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Err(err) = aether_core::storage::write_bytes_atomic(&snapshot_path, bytes) {
            eprintln!(
                "[aether-shield] warning: failed persisting snapshot '{}': {err}",
                snapshot_path.display()
            );
        }
    }

    pub fn refresh_tab_shields_with_js(&self, cosmetic_js: &str) {
        for (tid, wv) in &self.tab_state.tab_webviews {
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
        self.session.coalesce.shield_stats_dirty = false;
        self.session.coalesce.last_shield_emit = Instant::now();
        self.emit("event:shield-stats-updated", json!(stats));
    }

    pub(in crate::browser) fn shield_blocklist_changed(
        prev: &ShieldConfig,
        next: &ShieldConfig,
    ) -> bool {
        prev.custom_blocklist != next.custom_blocklist
            || prev.disabled_filter_lists != next.disabled_filter_lists
    }

    /// Rebuilds the 2-engine Shield off the UI thread, persists the binary snapshot, refreshes
    /// live tab cosmetic scripts via `UserEvent::FilterListsUpdated`, and optionally resolves a
    /// deferred IPC request (`custom_payload: Some(v)` resolves with `v`; `None` resolves with
    /// the applied `ShieldConfig`).
    pub(in crate::browser) fn spawn_shield_rebuild_off_thread(
        &self,
        next: ShieldConfig,
        disabled_changed: bool,
        deferred_reply: Option<(String, Option<Value>)>,
    ) {
        let filters_dir = self.storage_lock().data_dir().join("filters");
        let shield = Arc::clone(&self.shield);
        let proxy = self.proxy.clone();
        let reply_on_err = deferred_reply.as_ref().map(|(id, _)| id.clone());
        let proxy_on_err = self.proxy.clone();
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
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
            if let Some((ipc_id, custom_payload)) = deferred_reply {
                let payload = custom_payload.unwrap_or_else(|| json!(applied_cfg));
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload,
                });
            }
        }) {
            eprintln!("[aether-shield] background worker pool unavailable for rebuild: {err}");
            if let Some(ipc_id) = reply_on_err {
                let _ = proxy_on_err.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: false,
                    payload: json!(format!("Background worker pool unavailable: {err}")),
                });
            }
        }
    }

    pub(super) fn handle_shield_update_config_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let current_cfg = match self.shield.read() {
            Ok(s) => s.config().clone(),
            Err(_) => {
                return IpcReply::Immediate(msg.id.clone(), false, json!("Shield lock poisoned"));
            }
        };
        let next = match parse_shield_config_update(&current_cfg, msg.args.first()) {
            Ok(v) => v,
            Err(e) => return IpcReply::Immediate(msg.id.clone(), false, json!(e)),
        };
        let doh_changed = next.doh_provider != current_cfg.doh_provider
            || next.doh_custom_url != current_cfg.doh_custom_url
            || next.doh_enabled != current_cfg.doh_enabled;
        if doh_changed {
            if let Some(ref tunnel) = self.tunnel {
                let is_empty_custom = next.doh_provider.trim().eq_ignore_ascii_case("custom")
                    && next.doh_custom_url.trim().is_empty();
                if !is_empty_custom {
                    if let Err(err) =
                        tunnel.update_doh(next.doh_provider.clone(), next.doh_custom_url.clone())
                    {
                        return IpcReply::Immediate(msg.id.clone(), false, json!(err));
                    }
                }
                tunnel.set_doh_enabled(next.doh_enabled);
            }
        }

        let tracking_changed = next.enabled != current_cfg.enabled
            || next.block_third_party_cookies != current_cfg.block_third_party_cookies
            || next.strict_tracking_prevention != current_cfg.strict_tracking_prevention;
        let blocklist_changed = Self::shield_blocklist_changed(&current_cfg, &next);

        if !blocklist_changed {
            let applied = self
                .shield
                .write()
                .map(|mut s| s.update_config(next.clone()))
                .unwrap_or(next);
            webview2_hooks::resource_filter::set_shield_enabled_hint(applied.enabled);
            if tracking_changed {
                self.apply_tracking_prevention_to_tabs(&applied);
            }
            self.refresh_all_tab_shields();
            let mut settings = self.storage_lock().settings();
            settings.shield = applied.clone();
            self.save_and_emit_settings(settings);
            return IpcReply::Immediate(msg.id.clone(), true, json!(applied));
        }

        webview2_hooks::resource_filter::set_shield_enabled_hint(next.enabled);
        if tracking_changed {
            self.apply_tracking_prevention_to_tabs(&next);
        }
        let mut settings = self.storage_lock().settings();
        settings.shield = next.clone();
        self.save_and_emit_settings(settings);

        let disabled_changed = current_cfg.disabled_filter_lists != next.disabled_filter_lists;
        self.spawn_shield_rebuild_off_thread(next, disabled_changed, Some((msg.id.clone(), None)));
        IpcReply::Deferred
    }

    pub(in crate::browser) fn apply_tracking_prevention_to_tabs(&self, cfg: &ShieldConfig) {
        let block_3p = cfg.enabled && cfg.block_third_party_cookies;
        let strict_tp = cfg.enabled && cfg.strict_tracking_prevention;
        for wv in self.tab_state.tab_webviews.values() {
            webview2_hooks::theme_eco::update_tracking_prevention_with_strict(
                wv, block_3p, strict_tp,
            );
        }
    }

    pub(super) fn handle_shield_update_lists_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let filters_dir = self.storage_lock().data_dir().join("filters");
        let proxy_url = self.runtime.active_http_proxy_url();
        let shield = Arc::clone(&self.shield);
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let res = aether_shield::update_filter_lists_with_proxy_sync(
                &filters_dir,
                proxy_url.as_deref(),
            );
            apply_downloaded_filters_and_notify(&shield, &filters_dir, res, Some(ipc_id), &proxy);
        }) {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background worker pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_shield_set_list_enabled_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let (id, enabled) = if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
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
            return IpcReply::Immediate(msg.id.clone(), false, json!("Filter list ID is required"));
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
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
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
        }) {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background worker pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_shield_add_custom_url_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let raw_url = msg
            .args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("url").and_then(|u| u.as_str())))
            .unwrap_or("")
            .trim()
            .to_string();
        let filters_dir = self.storage_lock().data_dir().join("filters");
        let entry = match aether_shield::register_custom_filter_url(&filters_dir, &raw_url) {
            Ok(e) => e,
            Err(err) => return IpcReply::Immediate(msg.id.clone(), false, json!(err)),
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
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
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
        }) {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background worker pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_shield_remove_custom_url_deferred(
        &mut self,
        msg: &IpcMessage,
    ) -> IpcReply {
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
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let (total_rules, lists, cosmetic_js, stats, _) =
                rebuild_shield_off_thread_and_swap(&shield, &filters_dir, target_cfg);
            let _ = proxy.send_event(UserEvent::FilterListsUpdated {
                cosmetic_js: Some(cosmetic_js),
                total_rules,
                lists,
                stats,
                ipc_id: Some(ipc_id),
            });
        }) {
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background worker pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_shield_sync_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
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
            "security:get-bounce-status" => Ok(json!(
                webview2_hooks::navigation_gate::bounce_tracker_status()
            )),
            "security:purge-bounce-trackers" => {
                let min_age_ms = args
                    .first()
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.get("minAgeMs").and_then(|m| m.as_u64()))
                    })
                    .unwrap_or(0);
                let purged = self.purge_due_bounce_origins(min_age_ms);
                Ok(json!({
                    "purged": purged,
                    "count": purged.len(),
                    "status": webview2_hooks::navigation_gate::bounce_tracker_status(),
                }))
            }
            "security:add-bounce-protected-origin" => {
                let origin = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("origin").and_then(|o| o.as_str()))
                    })
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if origin.is_empty() {
                    return Some(Err("origin is required".to_string()));
                }
                webview2_hooks::navigation_gate::add_bounce_protected_origin(&origin);
                Ok(json!(
                    webview2_hooks::navigation_gate::bounce_tracker_status()
                ))
            }
            "security:remove-bounce-protected-origin" => {
                let origin = args
                    .first()
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("origin").and_then(|o| o.as_str()))
                    })
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if origin.is_empty() {
                    return Some(Err("origin is required".to_string()));
                }
                let removed =
                    webview2_hooks::navigation_gate::remove_bounce_protected_origin(&origin);
                Ok(json!({
                    "removed": removed,
                    "status": webview2_hooks::navigation_gate::bounce_tracker_status(),
                }))
            }
            _ => return None,
        };
        Some(res)
    }

    /// Drains bounce-tracker origins older than `min_age_ms`, skips whitelisted origins, and
    /// clears site storage via CDP on every mounted partition (or enqueues pending disk burns).
    pub fn purge_due_bounce_origins(&mut self, min_age_ms: u64) -> Vec<String> {
        let due = webview2_hooks::navigation_gate::take_due_bounce_purges(
            aether_core::models::now_millis(),
            min_age_ms,
        );
        if due.is_empty() {
            return Vec::new();
        }
        let filtered: Vec<String> = due
            .into_iter()
            .filter(|origin| {
                self.shield
                    .read()
                    .ok()
                    .map(|s| !s.is_whitelisted(origin))
                    .unwrap_or(true)
            })
            .collect();
        if filtered.is_empty() {
            return Vec::new();
        }
        let mut seen_parts = std::collections::HashSet::new();
        let mut live_targets = Vec::new();
        for tab in &self.tabs {
            let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
                continue;
            };
            let part = if tab.is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&tab.workspace_id)
            };
            if seen_parts.insert(part) {
                live_targets.push(wv);
            }
        }
        let mut unmounted_parts: Vec<String> = Vec::new();
        for ws in &self.tab_state.workspaces {
            if ws.is_private {
                continue;
            }
            let part = self.workspace_partition(&ws.id);
            if !part.starts_with("private:")
                && !seen_parts.contains(&part)
                && !unmounted_parts.contains(&part)
            {
                unmounted_parts.push(part);
            }
        }
        let data_dir =
            (!unmounted_parts.is_empty()).then(|| self.storage_lock().data_dir().to_path_buf());
        for origin in &filtered {
            if let Some(canon) = super::super::ipc_vault::extract_origin_strict(origin) {
                for wv in &live_targets {
                    let _ = webview2_hooks::clear_origin_storage_cdp(*wv, &canon);
                }
                if let Some(ref dir) = data_dir {
                    let pending: Vec<super::super::forgetful::PendingOriginBurn> = unmounted_parts
                        .iter()
                        .map(|ws_part| super::super::forgetful::PendingOriginBurn {
                            partition: ws_part.clone(),
                            origin: canon.clone(),
                        })
                        .collect();
                    super::super::forgetful::enqueue_pending_origin_burns(dir, &pending);
                }
            }
        }
        filtered
    }
}
