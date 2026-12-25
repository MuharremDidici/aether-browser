//! Deferred tab media/capture IPC, tab dispatcher, navigation history, zoom, and page-tool handlers.

use super::super::{arg_str, extract_origin_strict, BrowserEngine, IpcMessage, IpcReply};
use super::helpers::{
    build_cdp_screenshot_payload_from_raw, extract_error_page_retry_url, normalize_zoom_origin,
    parse_screenshot_request, parse_toggle_devtools_tab_id, parse_zoom_get_args,
    parse_zoom_set_args,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::INTERNAL_PROTOCOL;
use serde_json::{json, Value};
use tao::window::Window;

impl BrowserEngine {
    pub(in crate::browser) fn should_save_tab_screenshot_to_disk(&self, tab_id: &str) -> bool {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return true;
        };
        let forgetful_domains = if tab.is_private {
            Vec::new()
        } else {
            self.storage_lock()
                .settings_ref()
                .shield
                .forgetful_domains
                .clone()
        };
        super::super::forgetful::should_persist_origin_zoom(
            tab.is_private,
            &tab.url,
            &forgetful_domains,
        )
    }

    pub(in crate::browser) fn handle_ipc_tabs_deferred(
        &self,
        msg: &IpcMessage,
    ) -> Option<IpcReply> {
        let resolve_tab_id = || {
            msg.args
                .first()
                .and_then(|v| v.as_str())
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
                .unwrap_or_default()
        };
        match msg.channel.as_str() {
            "tab:capture-screenshot" | "tab:screenshot" | "screenshot:capture" => {
                Some(self.handle_tab_screenshot_deferred(msg))
            }
            "tab:get-reader-content" | "tab:reader-mode" => {
                let id = resolve_tab_id();
                let url = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::extract_reader_content_async(
                        wv,
                        id,
                        url,
                        msg.id.clone(),
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(msg.id.clone(), true, Value::Null))
            }
            "tab:save-pdf" | "tab:print-to-pdf" => {
                let id = resolve_tab_id();
                let dl_dir = self.resolve_download_dir();
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::print_to_pdf_async(
                        wv,
                        dl_dir,
                        msg.id.clone(),
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    json!({ "ok": false, "path": Value::Null }),
                ))
            }
            "tab:pip" => {
                let id = resolve_tab_id();
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::control_tab_media_async(
                        wv,
                        id,
                        "pip",
                        msg.id.clone(),
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    json!({ "ok": false, "error": "Tab webview is not available" }),
                ))
            }
            "tab:context-action" => {
                let obj = msg.args.first().cloned().unwrap_or(json!({}));
                if obj.get("action").and_then(|v| v.as_str()) != Some("save-image") {
                    return None;
                }
                let tab_id = obj
                    .get("tabId")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.tab_state.active_tab_id.clone())
                    .unwrap_or_default();
                let raw_img_url = obj.get("payload").and_then(|v| v.as_str()).unwrap_or("");
                let Ok(img_url) = super::super::ipc_data::validate_http_https_url(raw_img_url)
                else {
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        json!({ "ok": false }),
                    ));
                };
                self.spawn_save_image_task(msg.id.clone(), tab_id, img_url);
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }

    fn handle_tab_screenshot_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let (id, mode, clip) =
            parse_screenshot_request(&msg.args, self.tab_state.active_tab_id.as_deref());
        let save_to_disk = self.should_save_tab_screenshot_to_disk(&id);
        let Some(wv) = self.tab_state.tab_webviews.get(&id) else {
            return IpcReply::Immediate(msg.id.clone(), true, Value::Null);
        };
        if mode == "region" {
            let Some(c) = clip.filter(|c| c.width > 0 && c.height > 0) else {
                return IpcReply::Immediate(msg.id.clone(), true, Value::Null);
            };
            let proxy = self.proxy.clone();
            let ipc_id = msg.id.clone();
            webview2_hooks::cdp::capture_region_screenshot_raw_cdp(wv, c, move |raw_opt| {
                let proxy_bg = proxy.clone();
                let ipc_id_bg = ipc_id.clone();
                let queued = webview2_hooks::capture::spawn_bg_task(move || {
                    let payload = build_cdp_screenshot_payload_from_raw(
                        "region",
                        "aether-region",
                        raw_opt,
                        save_to_disk,
                    );
                    let _ = proxy_bg.send_event(UserEvent::ResolveIpc {
                        id: ipc_id_bg,
                        ok: true,
                        payload,
                    });
                });
                if !queued {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: Value::Null,
                    });
                }
            });
        } else if mode == "full" {
            let proxy = self.proxy.clone();
            let ipc_id = msg.id.clone();
            webview2_hooks::cdp::capture_fullpage_screenshot_raw_cdp(wv, move |raw_opt| {
                let proxy_bg = proxy.clone();
                let ipc_id_bg = ipc_id.clone();
                let queued = webview2_hooks::capture::spawn_bg_task(move || {
                    let payload = build_cdp_screenshot_payload_from_raw(
                        "full",
                        "aether-fullpage",
                        raw_opt,
                        save_to_disk,
                    );
                    let _ = proxy_bg.send_event(UserEvent::ResolveIpc {
                        id: ipc_id_bg,
                        ok: true,
                        payload,
                    });
                });
                if !queued {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: Value::Null,
                    });
                }
            });
        } else {
            webview2_hooks::cdp::capture_screenshot_async_opt(
                wv,
                msg.id.clone(),
                save_to_disk,
                self.proxy.clone(),
            );
        }
        IpcReply::Deferred
    }

    pub(in crate::browser) fn handle_ipc_tabs(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        if let Some(res) = self.handle_ipc_tab_lifecycle(channel, args, window) {
            return Some(res);
        }
        if let Some(res) = self.handle_ipc_tab_navigation(channel, args, window) {
            return Some(res);
        }
        self.handle_ipc_tab_zoom_and_tools(channel, args, window)
    }

    fn handle_ipc_tab_navigation(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:context-action" => Ok(self.handle_tab_context_action(args, window)),
            "tab:navigate" => {
                self.navigate(&arg_str(args, 0), &arg_str(args, 1), window);
                Ok(Value::Null)
            }
            "tab:go-back" => {
                self.go_back_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tab:go-forward" => {
                self.go_forward_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tab:get-nav-history" => {
                let (tab_id, dir) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.tab_state.active_tab_id.clone())
                            .unwrap_or_default(),
                        obj.get("dir")
                            .and_then(|v| v.as_str())
                            .unwrap_or("back")
                            .to_string(),
                    )
                } else {
                    (
                        args.first()
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(String::from)
                            .or_else(|| self.tab_state.active_tab_id.clone())
                            .unwrap_or_default(),
                        args.get(1)
                            .and_then(|v| v.as_str())
                            .unwrap_or("back")
                            .to_string(),
                    )
                };
                let entries = self
                    .tab_state
                    .tab_nav_history
                    .get(&tab_id)
                    .map(|stack| stack.entries_for_dir(&dir))
                    .unwrap_or_default();
                Ok(json!(entries))
            }
            "tab:reload" => {
                let id = arg_str(args, 0);
                let ignore_cache = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
                let _ = self.arm_reload_zoom_guard_for_tab(&id);
                let retry_url = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| extract_error_page_retry_url(&t.url));
                if let Some(target_url) = retry_url {
                    self.navigate(&id, &target_url, window);
                } else {
                    let was_suspended = self.tabs.iter().any(|t| t.id == id && t.is_suspended);
                    if was_suspended {
                        self.wake_tab(&id, window);
                    }
                    if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                        webview2_hooks::reload(wv, ignore_cache);
                    } else if !was_suspended {
                        self.wake_tab(&id, window);
                    }
                }
                if !self.overlay_visible
                    && self.tab_state.active_tab_id.as_deref() == Some(id.as_str())
                {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:stop" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(&arg_str(args, 0)) {
                    webview2_hooks::stop(wv);
                }
                Ok(Value::Null)
            }
            "tabs:set-scroll-y" => Ok(self.handle_tab_set_scroll_y(args)),
            _ => return None,
        };
        Some(res)
    }

    fn handle_tab_set_scroll_y(&mut self, args: &[Value]) -> Value {
        let (id, scroll_y) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            (
                obj.get("tabId")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.tab_state.active_tab_id.clone())
                    .unwrap_or_default(),
                obj.get("scrollY")
                    .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
                    .unwrap_or(0),
            )
        } else {
            (
                arg_str(args, 0),
                args.get(1)
                    .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
                    .unwrap_or(0),
            )
        };
        let clamped = u32::try_from(scroll_y).unwrap_or(u32::MAX);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.scroll_y = Some(clamped);
            self.persist_session();
            json!(true)
        } else {
            json!(false)
        }
    }

    fn handle_ipc_tab_zoom_and_tools(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:set-zoom" => Ok(self.handle_tab_set_zoom(args)),
            "zoom:set" => self.handle_origin_zoom_set(args),
            "zoom:get" => {
                let raw_origin = parse_zoom_get_args(args);
                let factor = normalize_zoom_origin(&raw_origin)
                    .ok()
                    .and_then(|origin| self.runtime.get_origin_zoom(&origin))
                    .unwrap_or(1.0);
                Ok(json!(factor))
            }
            "tab:hibernate" => Ok(json!(self.hibernate_tab(&arg_str(args, 0), window))),
            "tab:wake" => Ok(json!(self.wake_tab(&arg_str(args, 0), window))),
            "tab:hibernate-inactive" => {
                let ids: Vec<String> = self.hibernation_lock().find_all_inactive_tabs(
                    &self.tabs,
                    self.tab_state.active_tab_id.as_deref(),
                    &self.tab_state.split_view,
                );
                let mut count = 0usize;
                for id in ids {
                    if self.hibernate_tab(&id, window) {
                        count += 1;
                    }
                }
                Ok(json!(count))
            }
            "tab:find-in-page" => {
                let id = arg_str(args, 0);
                let text = arg_str(args, 1);
                let opts = args.get(2).cloned().unwrap_or(json!({}));
                let forward = opts
                    .get("forward")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let match_case = opts
                    .get("matchCase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let find_next = opts
                    .get("findNext")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::find_in_page(
                        wv,
                        id,
                        &text,
                        forward,
                        match_case,
                        find_next,
                        self.proxy.clone(),
                    );
                }
                Ok(Value::Null)
            }
            "tab:stop-find" => {
                let id = arg_str(args, 0);
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::stop_find(wv);
                }
                if !self.overlay_visible
                    && self.tab_state.active_tab_id.as_deref() == Some(id.as_str())
                {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:toggle-devtools" => {
                let id =
                    parse_toggle_devtools_tab_id(args, self.tab_state.active_tab_id.as_deref());
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::toggle_devtools(wv);
                }
                Ok(Value::Null)
            }
            "tab:print" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(&arg_str(args, 0)) {
                    let _ = wv.evaluate_script("window.print()");
                }
                Ok(Value::Null)
            }
            "tab:view-source" => {
                self.open_view_source_for_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_tab_set_zoom(&mut self, args: &[Value]) -> Value {
        let id = arg_str(args, 0);
        let default_zoom = {
            let z = self.storage_lock().settings_ref().default_zoom_factor;
            if z.is_finite() { z.clamp(0.25, 3.0) } else { 1.0 }
        };
        let factor = args.get(1).and_then(|v| v.as_f64()).unwrap_or(default_zoom);
        let applied = self.apply_explicit_tab_zoom(&id, factor);
        self.persist_session();
        json!(applied)
    }

    fn handle_origin_zoom_set(&mut self, args: &[Value]) -> Result<Value, String> {
        let (raw_origin, factor) = parse_zoom_set_args(args)?;
        let origin = normalize_zoom_origin(&raw_origin)?;
        let active_private_for_origin = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|aid| self.tabs.iter().find(|t| t.id == aid))
            .is_some_and(|t| {
                t.is_private && extract_origin_strict(&t.url).as_deref() == Some(origin.as_str())
            });
        let forgetful_domains = if active_private_for_origin {
            Vec::new()
        } else {
            self.storage_lock()
                .settings_ref()
                .shield
                .forgetful_domains
                .clone()
        };
        if super::super::forgetful::should_persist_origin_zoom(
            active_private_for_origin,
            &origin,
            &forgetful_domains,
        ) {
            self.runtime.set_origin_zoom(&origin, factor);
        }
        let mut matched_ids = Vec::new();
        for tab in &mut self.tabs {
            if extract_origin_strict(&tab.url).as_deref() == Some(origin.as_str()) {
                tab.zoom_factor = factor;
                matched_ids.push(tab.id.clone());
            }
        }
        for id in &matched_ids {
            super::super::tab_health::clear_reload_zoom_guard(id);
            if let Some(wv) = self.tab_state.tab_webviews.get(id) {
                webview2_hooks::set_zoom_factor(wv, factor);
            }
        }
        if !matched_ids.is_empty() {
            self.emit_tabs_now();
            self.persist_session();
        }
        Ok(json!(factor))
    }

    pub(in crate::browser) fn go_back_tab(&mut self, tab_id: &str, window: &Window) {
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            if webview2_hooks::go_back(wv) {
                if let Some(stack) = self.tab_state.tab_nav_history.get_mut(tab_id) {
                    stack.step_back();
                }
            }
        } else {
            let fallback_url = self.tabs.iter().find(|t| t.id == tab_id).and_then(|tab| {
                let stack = self.tab_state.tab_nav_history.get_mut(tab_id)?;
                if let Some(prev) = stack.step_back_url() {
                    Some(prev)
                } else if tab.url.starts_with(INTERNAL_PROTOCOL) {
                    let retry = extract_error_page_retry_url(&tab.url);
                    stack.current_url().and_then(|cur| {
                        if retry.as_deref() != Some(cur) && cur != tab.url {
                            Some(cur.to_string())
                        } else {
                            None
                        }
                    })
                } else {
                    None
                }
            });
            if let Some(url) = fallback_url {
                self.navigate(tab_id, &url, window);
            }
        }
        if !self.overlay_visible && self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.focus_active_tab();
        }
    }

    pub(in crate::browser) fn go_forward_tab(&mut self, tab_id: &str, window: &Window) {
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            if webview2_hooks::go_forward(wv) {
                if let Some(stack) = self.tab_state.tab_nav_history.get_mut(tab_id) {
                    stack.step_forward();
                }
            }
        } else {
            let fallback_url = self
                .tab_state
                .tab_nav_history
                .get_mut(tab_id)
                .and_then(|stack| stack.step_forward_url());
            if let Some(url) = fallback_url {
                self.navigate(tab_id, &url, window);
            }
        }
        if !self.overlay_visible && self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.focus_active_tab();
        }
    }
}
