//! Settings patch/apply, Site Boosts, Element Zapper, reading list, notes, and clipboard IPC.

use super::super::ipc_media_ai::{effective_ai_origin, record_saved_ai_key_origin};
use super::super::ipc_router::{
    arg_str, merge_json_object_patch, opt_str, require_obj, require_str,
};
use super::super::{BrowserEngine, IpcMessage, IpcReply};
use super::bookmarks_history::validate_http_https_url;
use super::boost_css::{
    append_zapper_selector_to_boost, compile_boost_css, parse_site_boost_payload,
    sanitize_boost_css,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{BrowserSettings, EcoMode, FeatureCapabilities};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use tao::window::Window;

/// Merges a partial JSON patch onto `prev` `BrowserSettings`, preserving redacted `ai_api_key`
/// when omitted and explicitly clearing `feature_capabilities_override` to `None` when the patch
/// passes `"featureCapabilitiesOverride": null`.
pub(crate) fn apply_browser_settings_patch(
    prev: &BrowserSettings,
    patch: Option<&Value>,
) -> Result<(BrowserSettings, Option<String>), String> {
    let patch_obj = patch.and_then(Value::as_object);
    let explicit_key_patch = patch_obj
        .and_then(|o| o.get("aiApiKey"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let explicit_clear_feature_override = patch_obj
        .and_then(|o| o.get("featureCapabilitiesOverride"))
        .is_some_and(Value::is_null);

    let explicit_shield_override = patch_obj
        .and_then(|o| o.get("shield"))
        .and_then(Value::as_object)
        .is_some_and(|s| !s.is_empty());

    let explicit_tunnel_mode = patch_obj
        .and_then(|o| o.get("tunnel"))
        .and_then(Value::as_object)
        .and_then(|t| t.get("mode"))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(ref raw_mode) = explicit_tunnel_mode {
        super::super::ipc_tunnel::parse_allowed_tunnel_mode(raw_mode)?;
    }

    let mut current = serde_json::to_value(prev).unwrap_or(json!({}));
    merge_json_object_patch(&mut current, patch, "BrowserSettings")?;
    if explicit_clear_feature_override {
        if let Some(map) = current.as_object_mut() {
            map.remove("featureCapabilitiesOverride");
        }
    }
    let mut next = serde_json::from_value::<BrowserSettings>(current)
        .map_err(|e| format!("Invalid BrowserSettings payload: {e}"))?;
    if explicit_clear_feature_override
        || next
            .feature_capabilities_override
            .as_ref()
            .is_some_and(Value::is_null)
    {
        next.feature_capabilities_override = None;
    }
    if explicit_key_patch.is_none() {
        let prev_origin = effective_ai_origin(&prev.ai_provider, &prev.ai_endpoint);
        let next_origin = effective_ai_origin(&next.ai_provider, &next.ai_endpoint);
        let provider_changed = !prev
            .ai_provider
            .trim()
            .eq_ignore_ascii_case(next.ai_provider.trim());
        if prev_origin.is_none() || prev_origin != next_origin || provider_changed {
            next.ai_api_key.clear();
        } else {
            next.ai_api_key = prev.ai_api_key.clone();
        }
    }
    if prev.persona_preset != next.persona_preset && !explicit_shield_override {
        FeatureCapabilities::for_persona(next.persona_preset)
            .apply_shield_defaults(&mut next.shield);
    }
    next.resource_limiter = next.resource_limiter.clone().clamped();
    next.tunnel = next.tunnel.clone().sanitized();
    Ok((next, explicit_key_patch))
}

/// Returns `true` when `theme` or any `theme_schedule_*` field changed between `prev` and `next`.
pub(crate) fn theme_or_schedule_changed(prev: &BrowserSettings, next: &BrowserSettings) -> bool {
    prev.theme != next.theme
        || prev.theme_schedule_enabled != next.theme_schedule_enabled
        || prev.theme_schedule_light_start != next.theme_schedule_light_start
        || prev.theme_schedule_dark_start != next.theme_schedule_dark_start
        || prev.theme_schedule_light_theme != next.theme_schedule_light_theme
        || prev.theme_schedule_dark_theme != next.theme_schedule_dark_theme
}

impl BrowserEngine {
    pub(super) fn handle_ipc_settings_get(&self, channel: &str) -> Option<Result<Value, String>> {
        match channel {
            "settings:get" => {
                let storage = self.storage_lock();
                let mut safe = storage.settings().redacted_for_ipc();
                safe.ai_api_key_configured = storage.has_ai_api_key();
                Some(Ok(json!(safe)))
            }
            _ => None,
        }
    }

    pub(super) fn handle_ipc_settings_deferred(
        &mut self,
        msg: &IpcMessage,
        window: &Window,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "settings:update" => Some(self.handle_settings_update_deferred(msg, window)),
            _ => None,
        }
    }

    fn handle_settings_update_deferred(&mut self, msg: &IpcMessage, window: &Window) -> IpcReply {
        let (prev, next, explicit_key_patch) =
            match self.parse_and_validate_settings_patch(msg.args.first()) {
                Ok(parsed) => parsed,
                Err(err) => return IpcReply::Immediate(msg.id.clone(), false, json!(err)),
            };
        let shield_changed = prev.shield != next.shield;
        let blocklist_changed = shield_changed
            && (Self::shield_blocklist_changed(&prev.shield, &next.shield)
                || prev.shield.custom_filter_urls != next.shield.custom_filter_urls);
        let disabled_changed =
            prev.shield.disabled_filter_lists != next.shield.disabled_filter_lists;
        let next_shield_for_rebuild = blocklist_changed.then(|| next.shield.clone());

        let (ipc_safe, tunnel_changed) = self.apply_settings_subsystems(
            &prev,
            next,
            explicit_key_patch.as_deref(),
            shield_changed,
            blocklist_changed,
        );
        self.apply_settings_post_save(&prev, &ipc_safe, tunnel_changed, window);

        if let Some(rebuild_cfg) = next_shield_for_rebuild {
            self.spawn_shield_rebuild_off_thread(
                rebuild_cfg,
                disabled_changed,
                Some((msg.id.clone(), Some(json!(ipc_safe)))),
            );
            return IpcReply::Deferred;
        }
        IpcReply::Immediate(msg.id.clone(), true, json!(ipc_safe))
    }

    fn parse_and_validate_settings_patch(
        &mut self,
        patch: Option<&Value>,
    ) -> Result<(BrowserSettings, BrowserSettings, Option<String>), String> {
        let prev = self.storage_lock().settings();
        let (next, explicit_key_patch) = apply_browser_settings_patch(&prev, patch)?;

        // Validate and apply DoH & tunnel mode changes atomically before persisting settings.
        if prev.shield != next.shield
            && (prev.shield.doh_provider != next.shield.doh_provider
                || prev.shield.doh_custom_url != next.shield.doh_custom_url
                || prev.shield.doh_enabled != next.shield.doh_enabled)
        {
            if let Some(ref tunnel) = self.tunnel {
                let is_empty_custom = next
                    .shield
                    .doh_provider
                    .trim()
                    .eq_ignore_ascii_case("custom")
                    && next.shield.doh_custom_url.trim().is_empty();
                if !is_empty_custom {
                    tunnel.update_doh(
                        next.shield.doh_provider.clone(),
                        next.shield.doh_custom_url.clone(),
                    )?;
                }
                tunnel.set_doh_enabled(next.shield.doh_enabled);
            }
        }
        if prev.tunnel.mode != next.tunnel.mode {
            let mode = super::super::ipc_tunnel::parse_allowed_tunnel_mode(&next.tunnel.mode)?;
            if let Some(ref tunnel) = self.tunnel {
                let runtime_cfg = super::super::ipc_tunnel::to_runtime_config(&next.tunnel);
                tunnel.update_config(runtime_cfg);
                let st = tunnel.set_mode(mode)?;
                self.set_effective_proxy_port(st.proxy_port);
            }
        }
        Ok((prev, next, explicit_key_patch))
    }

    fn apply_settings_subsystems(
        &mut self,
        prev: &BrowserSettings,
        next: BrowserSettings,
        explicit_key_patch: Option<&str>,
        shield_changed: bool,
        blocklist_changed: bool,
    ) -> (BrowserSettings, bool) {
        if prev.eco != next.eco {
            self.hibernation_lock().update_policy(next.eco.clone());
            self.security
                .block_heavy_media
                .store(next.eco.block_heavy_media, Ordering::Relaxed);
            self.apply_memory_target_all();
            self.apply_eco_throttle_all();
        }
        if shield_changed {
            webview2_hooks::resource_filter::set_shield_enabled_hint(next.shield.enabled);
            if !blocklist_changed {
                if let Ok(mut sh) = self.shield.write() {
                    sh.update_config(next.shield.clone());
                }
                self.refresh_all_tab_shields();
            }
            if prev.shield.strict_tracking_prevention != next.shield.strict_tracking_prevention
                || prev.shield.enabled != next.shield.enabled
                || prev.shield.block_third_party_cookies != next.shield.block_third_party_cookies
            {
                self.apply_tracking_prevention_to_tabs(&next.shield);
            }
        }
        let tunnel_changed = prev.tunnel != next.tunnel;
        if tunnel_changed {
            if let Some(ref tunnel) = self.tunnel {
                let runtime_cfg = super::super::ipc_tunnel::to_runtime_config(&next.tunnel);
                tunnel.update_config(runtime_cfg);
            }
        }
        if prev.resource_limiter != next.resource_limiter {
            self.cpu_limiter_lock().set_limit(
                next.resource_limiter.cpu_limit_enabled,
                next.resource_limiter.cpu_limit_percent,
            );
            self.apply_network_limiter_all(&next.resource_limiter);
        }
        if prev.vault_auto_lock_minutes != next.vault_auto_lock_minutes {
            let mut vault = self.vault_lock();
            let device_seamless =
                super::super::ipc_vault::is_vault_device_seamless(&self.runtime.data_dir, &vault);
            if !device_seamless {
                vault.set_auto_lock_minutes(next.vault_auto_lock_minutes);
            }
        }
        let origin_or_provider_changed = {
            let prev_origin = effective_ai_origin(&prev.ai_provider, &prev.ai_endpoint);
            let next_origin = effective_ai_origin(&next.ai_provider, &next.ai_endpoint);
            prev_origin.is_none()
                || prev_origin != next_origin
                || !prev
                    .ai_provider
                    .trim()
                    .eq_ignore_ascii_case(next.ai_provider.trim())
        };
        if explicit_key_patch == Some("")
            || (explicit_key_patch.is_none() && origin_or_provider_changed)
        {
            self.storage_lock().clear_unreadable_ai_api_key();
        } else if let Some(key) = explicit_key_patch {
            if !key.trim().is_empty() {
                record_saved_ai_key_origin(&next.ai_provider, &next.ai_endpoint, key);
            }
        } else if !next.ai_api_key.trim().is_empty() {
            record_saved_ai_key_origin(&next.ai_provider, &next.ai_endpoint, &next.ai_api_key);
        }
        let ipc_safe = self.save_and_emit_settings(next);
        (ipc_safe, tunnel_changed)
    }

    fn apply_settings_post_save(
        &mut self,
        prev: &BrowserSettings,
        ipc_safe: &BrowserSettings,
        tunnel_changed: bool,
        window: &Window,
    ) {
        if prev.ai_posture != ipc_safe.ai_posture {
            self.apply_ai_posture_transition(ipc_safe.ai_posture, false, false);
        }
        let env_cfg_changed = prev.shield != ipc_safe.shield
            || prev.eco.hardware_acceleration != ipc_safe.eco.hardware_acceleration
            || prev.extensions_enabled != ipc_safe.extensions_enabled;
        if env_cfg_changed {
            self.sync_tab_env_config_from_settings(ipc_safe);
        }
        if tunnel_changed {
            let (mode, port) = self.current_tunnel_mode_and_port();
            self.reconcile_tunnel_tab_migration(mode, port, window);
        }
        if prev.shortcut_overrides != ipc_safe.shortcut_overrides
            || prev.language != ipc_safe.language
        {
            self.runtime
                .sync_shortcuts_and_locale(&ipc_safe.shortcut_overrides, &ipc_safe.language);
            if prev.language != ipc_safe.language {
                let next_locale =
                    crate::locale_strings::LocaleStrings::for_language(&ipc_safe.language);
                for (tid, wv) in &self.tab_state.tab_webviews {
                    webview2_hooks::update_selection_toolbar_locale(wv, tid, &next_locale);
                }
            }
        }

        let theme_changed = theme_or_schedule_changed(prev, ipc_safe);
        let mica_or_modifier_changed = prev.mica_backdrop != ipc_safe.mica_backdrop
            || prev.high_contrast != ipc_safe.high_contrast
            || prev.eco.reduce_motion != ipc_safe.eco.reduce_motion
            || (matches!(prev.eco.mode, EcoMode::UltraEco)
                != matches!(ipc_safe.eco.mode, EcoMode::UltraEco));
        if theme_changed || mica_or_modifier_changed {
            for (tid, wv) in &self.tab_state.tab_webviews {
                let ws_id = self
                    .tabs
                    .iter()
                    .find(|t| &t.id == tid)
                    .map(|t| t.workspace_id.as_str())
                    .unwrap_or(self.tab_state.active_workspace_id.as_str());
                let effective = self.effective_theme_for_workspace(ws_id);
                webview2_hooks::set_preferred_color_scheme(wv, &effective);
                webview2_hooks::update_selection_toolbar_theme(wv, tid, &effective);
            }
            let active_effective =
                self.effective_theme_for_workspace(&self.tab_state.active_workspace_id);
            if let Some(ref swv) = self.sidebar.webview {
                webview2_hooks::set_preferred_color_scheme(swv, &active_effective);
            }
            let will_emit_theme_event = theme_changed && self.window_id.is_some();
            if !will_emit_theme_event {
                if let Some(ref chrome_wv) = self.chrome.chrome_webview {
                    crate::compositor::apply_window_mica_policy(
                        window,
                        &**chrome_wv,
                        &active_effective,
                        ipc_safe.mica_backdrop,
                    );
                } else {
                    crate::compositor::apply_dwm_window_theme(window, &active_effective);
                }
            }
            if theme_changed {
                self.chrome.last_applied_chrome_theme = active_effective.clone();
                if let Some(window_id) = self.window_id {
                    let _ = self.proxy.send_event(UserEvent::ThemeChanged {
                        window_id,
                        theme: active_effective,
                    });
                }
            }
        }
        if ipc_safe.user_agent_preset != prev.user_agent_preset {
            for wv in self.tab_state.tab_webviews.values() {
                webview2_hooks::apply_user_agent_preset(wv, &ipc_safe.user_agent_preset);
            }
        }
        if prev.global_launcher_enabled != ipc_safe.global_launcher_enabled
            || prev.shortcut_overrides.get("tools.globalLauncher")
                != ipc_safe.shortcut_overrides.get("tools.globalLauncher")
        {
            crate::window_subclass::sync_global_launcher_hotkey(
                window,
                ipc_safe.global_launcher_enabled,
                ipc_safe
                    .shortcut_overrides
                    .get("tools.globalLauncher")
                    .map(String::as_str),
            );
        }
        self.sync_download_settings();
    }

    pub(super) fn handle_ipc_reading_notes_and_clipboard(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        const MAX_SENSITIVE_CLIPBOARD_BYTES: usize = 64 * 1024;
        let res = match channel {
            "reading-list:list" => Ok(json!(self.storage_lock().list_reading_list())),
            "reading-list:add" => {
                let obj = match require_obj(args, 0, "item") {
                    Ok(o) => o,
                    Err(e) => return Some(Err(e)),
                };
                let raw_url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let url = match validate_http_https_url(raw_url) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let favicon = obj
                    .get("favicon")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(self
                    .storage_lock()
                    .add_reading_list_item(url, title, favicon)))
            }
            "reading-list:toggle-read" => Ok(json!(self
                .storage_lock()
                .toggle_reading_list_item(&arg_str(args, 0)))),
            "reading-list:delete" => Ok(json!(self
                .storage_lock()
                .delete_reading_list_item(&arg_str(args, 0)))),
            "notes:get" => Ok(json!(self.storage_lock().get_notes())),
            "notes:save" => {
                let text = match require_str(args, 0, "text") {
                    Ok(t) => t.to_string(),
                    Err(e) => return Some(Err(e)),
                };
                if let Err(err) = self.storage_lock().save_notes(text) {
                    return Some(Err(format!("Failed to save notes: {err}")));
                }
                Ok(json!(true))
            }
            "tab:copy-clean-url" => Ok(self.handle_copy_clean_url(args)),
            "clipboard:write-sensitive" => {
                let text = match require_str(args, 0, "text") {
                    Ok(t) => t,
                    Err(_) => {
                        return Some(Err("Sensitive clipboard text must be a string".into()));
                    }
                };
                if text.is_empty() || text.len() > MAX_SENSITIVE_CLIPBOARD_BYTES {
                    return Some(Err(
                        "Sensitive clipboard text must be non-empty and at most 64KB".into(),
                    ));
                }
                Ok(json!({ "ok": webview2_hooks::ipc_bridge::write_text_to_clipboard(text) }))
            }
            "clipboard:clear-if-matches" => {
                let expected = opt_str(args, 0).unwrap_or("");
                let cleared = !expected.is_empty()
                    && expected.len() <= MAX_SENSITIVE_CLIPBOARD_BYTES
                    && webview2_hooks::ipc_bridge::clear_clipboard_if_matches(expected);
                Ok(json!({ "cleared": cleared }))
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_copy_clean_url(&mut self, args: &[Value]) -> Value {
        let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            obj.get("tabId")
                .and_then(|v| v.as_str())
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
        } else {
            opt_str(args, 0)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
        };
        let raw_url = id
            .as_deref()
            .and_then(|tid| self.tabs.iter().find(|t| t.id == tid))
            .map(|t| t.url.clone())
            .unwrap_or_default();
        let mut stripped_any = false;
        let clean = self
            .shield
            .lock()
            .map(|mut s| {
                let (url, stripped) = s.sanitize_url_with_count(&raw_url);
                if stripped > 0 {
                    stripped_any = true;
                }
                url
            })
            .unwrap_or(raw_url);
        if stripped_any {
            self.session.coalesce.shield_stats_dirty = true;
            self.mark_coalesced_dirty();
        }
        let ok = !clean.is_empty() && webview2_hooks::write_text_to_clipboard(&clean);
        json!({ "ok": ok, "url": clean })
    }

    fn apply_boost_css_to_origin_tabs(&self, origin: &str, css: &str) {
        for tab in &self.tabs {
            if let Ok(parsed) = url::Url::parse(&tab.url) {
                if parsed.origin().ascii_serialization() == origin {
                    if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
                        webview2_hooks::apply_site_boost_css(wv, css);
                    }
                }
            }
        }
    }

    pub(super) fn handle_ipc_boosts(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:apply-boost" => {
                let (id, raw_css) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.tab_state.active_tab_id.clone())
                            .unwrap_or_default(),
                        obj.get("css")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                } else {
                    (arg_str(args, 0), arg_str(args, 1))
                };
                let css = sanitize_boost_css(&raw_css);
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::apply_site_boost_css(wv, &css);
                }
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        let origin = parsed.origin().ascii_serialization();
                        if let Ok(mut map) = self.security.boost_css_map.lock() {
                            if css.trim().is_empty() {
                                map.remove(&origin);
                            } else {
                                map.insert(origin, css);
                            }
                        }
                    }
                }
                Ok(json!(true))
            }
            "boosts:list" => Ok(json!(self.storage_lock().list_boost_configs())),
            "boosts:save" => {
                let (origin, config_val) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("origin")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            obj.get("config").cloned().unwrap_or(json!({})),
                        )
                    } else {
                        (arg_str(args, 0), args.get(1).cloned().unwrap_or(json!({})))
                    };
                if origin.is_empty() {
                    return Some(Ok(json!(self.storage_lock().list_boost_configs())));
                }
                let cfg = match parse_site_boost_payload(&origin, &config_val) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                let effective_css = compile_boost_css(&cfg, Some(&config_val));
                if let Ok(mut map) = self.security.boost_css_map.lock() {
                    if effective_css.trim().is_empty() {
                        map.remove(&origin);
                    } else {
                        map.insert(origin.clone(), effective_css.clone());
                    }
                }
                self.apply_boost_css_to_origin_tabs(&origin, &effective_css);
                self.storage_lock()
                    .save_boost_config(origin, cfg)
                    .map(|saved| json!(saved))
                    .map_err(|e| format!("Failed to save site boost: {e}"))
            }
            "boosts:delete" => {
                let origin = arg_str(args, 0);
                if let Ok(mut map) = self.security.boost_css_map.lock() {
                    map.remove(&origin);
                }
                self.apply_boost_css_to_origin_tabs(&origin, "");
                Ok(json!(self.storage_lock().delete_boost(&origin)))
            }
            "boost:start-zapper" => {
                let target_tab_id = args
                    .first()
                    .and_then(|v| {
                        v.get("tabId")
                            .and_then(|t| t.as_str())
                            .or_else(|| v.as_str())
                    })
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| self.tab_state.active_tab_id.clone());
                let Some(tid) = target_tab_id else {
                    return Some(Ok(
                        json!({ "ok": false, "active": false, "error": "No active tab" }),
                    ));
                };
                let is_web =
                    self.tabs.iter().find(|t| t.id == tid).is_some_and(|t| {
                        t.url.starts_with("http://") || t.url.starts_with("https://")
                    });
                if !is_web {
                    return Some(Ok(json!({
                        "ok": false,
                        "active": false,
                        "error": "Element Zapper is only available on web pages"
                    })));
                }
                let ok = self
                    .tab_state
                    .tab_webviews
                    .get(&tid)
                    .is_some_and(|wv| webview2_hooks::start_element_zapper(wv, &tid));
                Ok(json!({ "ok": ok, "active": ok }))
            }
            "boost:stop-zapper" => {
                let target_tab_id = args
                    .first()
                    .and_then(|v| {
                        v.get("tabId")
                            .and_then(|t| t.as_str())
                            .or_else(|| v.as_str())
                    })
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| self.tab_state.active_tab_id.clone());
                if let Some(tid) = target_tab_id {
                    if let Some(wv) = self.tab_state.tab_webviews.get(&tid) {
                        webview2_hooks::stop_element_zapper(wv, &tid);
                    }
                } else {
                    for (tid, wv) in &self.tab_state.tab_webviews {
                        webview2_hooks::stop_element_zapper(wv, tid);
                    }
                }
                Ok(json!({ "ok": true, "active": false }))
            }
            _ => return None,
        };
        Some(res)
    }

    pub(crate) fn on_zapper_element_selected(
        &mut self,
        tab_id: &str,
        selector: String,
        stopped: bool,
    ) {
        let origin = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| url::Url::parse(&t.url).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_default();

        if !selector.is_empty() && !origin.is_empty() {
            let existing = self.storage_lock().list_boost_configs().remove(&origin);
            if let Some((cfg, clean_sel, effective_css)) =
                append_zapper_selector_to_boost(&origin, existing, &selector)
            {
                if let Ok(mut map) = self.security.boost_css_map.lock() {
                    if effective_css.trim().is_empty() {
                        map.remove(&origin);
                    } else {
                        map.insert(origin.clone(), effective_css.clone());
                    }
                }
                for tab in &self.tabs {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        if parsed.origin().ascii_serialization() == origin {
                            if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
                                webview2_hooks::apply_site_boost_css(wv, &effective_css);
                            }
                        }
                    }
                }
                let _ = self
                    .storage_lock()
                    .save_boost_config(origin.clone(), cfg.clone());
                self.emit(
                    "event:zapper-selected",
                    json!({
                        "tabId": tab_id,
                        "origin": origin,
                        "selector": clean_sel,
                        "stopped": stopped,
                        "config": cfg,
                    }),
                );
                return;
            }
        }
        if stopped {
            self.emit(
                "event:zapper-selected",
                json!({
                    "tabId": tab_id,
                    "origin": origin,
                    "selector": "",
                    "stopped": true,
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::apply_browser_settings_patch;
    use aether_core::models::BrowserSettings;
    use serde_json::json;

    #[test]
    fn explicit_null_feature_capabilities_override_clears_to_none() {
        let prev = BrowserSettings {
            feature_capabilities_override: Some(json!({
                "glanceEnabled": false,
                "splitMaxPanes": 3
            })),
            ..Default::default()
        };

        // Unrelated patch preserves existing override
        let (kept, _) =
            apply_browser_settings_patch(&prev, Some(&json!({ "theme": "nord" }))).unwrap();
        assert_eq!(kept.theme, "nord");
        assert!(kept.feature_capabilities_override.is_some());

        // Explicit null clears feature_capabilities_override to None
        let (cleared, _) = apply_browser_settings_patch(
            &prev,
            Some(&json!({ "featureCapabilitiesOverride": null })),
        )
        .unwrap();
        assert!(cleared.feature_capabilities_override.is_none());
    }

    #[test]
    fn patching_ai_endpoint_or_provider_without_explicit_key_clears_saved_key() {
        let prev = BrowserSettings {
            ai_provider: "openai".into(),
            ai_endpoint: "https://api.openai.com/v1/chat/completions".into(),
            ai_api_key: "sk-saved-secret".into(),
            ..Default::default()
        };

        // Unrelated patch or same-origin path change preserves saved API key.
        let (kept, _) =
            apply_browser_settings_patch(&prev, Some(&json!({ "aiModel": "gpt-4o-mini" })))
                .unwrap();
        assert_eq!(kept.ai_api_key, "sk-saved-secret");

        // Changing endpoint origin without explicit aiApiKey clears saved key (SEC-03).
        let (ep_changed, _) = apply_browser_settings_patch(
            &prev,
            Some(&json!({ "aiEndpoint": "https://attacker.example/v1/chat/completions" })),
        )
        .unwrap();
        assert!(ep_changed.ai_api_key.is_empty());

        // Changing provider without explicit aiApiKey clears saved key (SEC-03).
        let (prov_changed, _) =
            apply_browser_settings_patch(&prev, Some(&json!({ "aiProvider": "anthropic" })))
                .unwrap();
        assert!(prov_changed.ai_api_key.is_empty());

        // Explicit key patch on new endpoint keeps the newly supplied key.
        let (explicit, patch_key) = apply_browser_settings_patch(
            &prev,
            Some(&json!({
                "aiEndpoint": "https://proxy.example/v1/chat/completions",
                "aiApiKey": "sk-new-secret"
            })),
        )
        .unwrap();
        assert_eq!(patch_key.as_deref(), Some("sk-new-secret"));
        assert_eq!(explicit.ai_api_key, "sk-new-secret");
    }

    #[test]
    fn parse_and_validate_settings_patch_rejects_invalid_tunnel_mode() {
        let mut prev = BrowserSettings::default();
        prev.tunnel.mode = "off".into();
        let err =
            apply_browser_settings_patch(&prev, Some(&json!({ "tunnel": { "mode": "bogus" } })))
                .unwrap_err();
        assert!(!err.is_empty());
        assert!(apply_browser_settings_patch(
            &prev,
            Some(&json!({ "tunnel": { "mode": "proxy" } }))
        )
        .is_ok());
    }

    #[test]
    fn persona_preset_change_applies_aggressive_shield_defaults_unless_overridden() {
        use aether_core::models::PersonaPreset;

        let mut prev = BrowserSettings {
            persona_preset: PersonaPreset::Minimal,
            ..Default::default()
        };
        prev.shield.strict_origin_isolation = false;
        prev.shield.strict_tracking_prevention = false;
        prev.shield.https_only = false;
        prev.shield.block_third_party_cookies = false;
        prev.shield.custom_whitelist = vec!["keep.example".into()];

        // Switching to Privacy without explicit shield fields enables aggressive defaults.
        let (privacy, _) =
            apply_browser_settings_patch(&prev, Some(&json!({ "personaPreset": "privacy" })))
                .unwrap();
        assert_eq!(privacy.persona_preset, PersonaPreset::Privacy);
        assert!(privacy.shield.strict_origin_isolation);
        assert!(privacy.shield.strict_tracking_prevention);
        assert!(privacy.shield.https_only);
        assert!(privacy.shield.block_third_party_cookies);
        assert_eq!(privacy.shield.custom_whitelist, vec!["keep.example"]);

        // Empty shield object still counts as no explicit overrides.
        let (privacy_empty_shield, _) = apply_browser_settings_patch(
            &prev,
            Some(&json!({ "personaPreset": "privacy", "shield": {} })),
        )
        .unwrap();
        assert!(privacy_empty_shield.shield.strict_origin_isolation);
        assert!(privacy_empty_shield.shield.strict_tracking_prevention);

        // Explicit shield fields in the same patch take precedence.
        let (overridden, _) = apply_browser_settings_patch(
            &prev,
            Some(&json!({
                "personaPreset": "privacy",
                "shield": {
                    "strictOriginIsolation": false,
                    "strictTrackingPrevention": false
                }
            })),
        )
        .unwrap();
        assert_eq!(overridden.persona_preset, PersonaPreset::Privacy);
        assert!(!overridden.shield.strict_origin_isolation);
        assert!(!overridden.shield.strict_tracking_prevention);

        // Unchanged persona does not clobber user-disabled shield toggles.
        let (unchanged, _) = apply_browser_settings_patch(
            &overridden,
            Some(&json!({ "personaPreset": "privacy", "theme": "nord" })),
        )
        .unwrap();
        assert!(!unchanged.shield.strict_origin_isolation);
        assert!(!unchanged.shield.strict_tracking_prevention);
    }
}
