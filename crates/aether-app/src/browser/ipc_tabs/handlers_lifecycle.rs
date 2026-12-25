//! Tab lifecycle IPC handlers and batch close cleanup/workspace finalization.

use super::super::forgetful::is_url_forgetful;
use super::super::{arg_str, BrowserEngine};
use super::helpers::{
    parse_tab_ids_arg, reorder_tab_in_list, select_next_active_tab_after_batch_close,
    toggle_pin_and_reposition, PENDING_HISTORY_TABS,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{now_millis, INTERNAL_PROTOCOL};
use serde_json::{json, Value};
use std::collections::HashSet;
use tao::window::Window;

impl BrowserEngine {
    pub fn close_tabs_batch(&mut self, tab_ids: &[String], window: &Window) -> usize {
        let close_set: HashSet<&str> = tab_ids
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if close_set.is_empty() {
            return 0;
        }
        let closing_ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| close_set.contains(t.id.as_str()))
            .map(|t| t.id.clone())
            .collect();
        if closing_ids.is_empty() {
            return 0;
        }
        let active_idx_before = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|aid| self.tabs.iter().position(|t| t.id == aid));
        let active_ws = self.tab_state.active_workspace_id.clone();

        self.burn_forgetful_origins_for_closing_tabs(&closing_ids);

        let closing_lookup: HashSet<&str> = closing_ids.iter().map(String::as_str).collect();
        let mut removed = Vec::with_capacity(closing_ids.len());
        let mut surviving = Vec::with_capacity(self.tabs.len().saturating_sub(closing_ids.len()));
        for tab in self.tabs.drain(..) {
            if closing_lookup.contains(tab.id.as_str()) {
                removed.push(tab);
            } else {
                surviving.push(tab);
            }
        }
        self.tabs = surviving;

        if let Ok(mut guard) = self.shield.write() {
            for tab in &removed {
                guard.prune_tab(&tab.id);
            }
        }

        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let now = now_millis();
        let mut closed_active = false;
        let mut closed_private = false;
        let mut removed_ids_for_split: Vec<String> = Vec::with_capacity(removed.len());
        for tab in &removed {
            removed_ids_for_split.push(tab.id.clone());
            let (was_active, was_private, _broke_split) =
                self.cleanup_closed_tab_state(tab, &forgetful_domains, now);
            closed_active |= was_active;
            closed_private |= was_private;
        }
        self.tab_state
            .closed_tabs
            .truncate(super::super::MAX_CLOSED_TABS);

        if closed_private {
            self.wipe_private_context_if_empty();
            self.purge_private_downloads_if_empty();
        }
        if self.tab_state.split_view.enabled && !removed_ids_for_split.is_empty() {
            let refs: Vec<&str> = removed_ids_for_split.iter().map(String::as_str).collect();
            self.handle_removed_tabs_in_split(&refs);
        }

        self.finalize_workspace_after_batch_close(
            active_ws,
            closed_active,
            active_idx_before,
            window,
        );
        removed.len()
    }

    fn cleanup_closed_tab_state(
        &mut self,
        tab: &aether_core::models::Tab,
        forgetful_domains: &[String],
        now: u64,
    ) -> (bool, bool, bool) {
        webview2_hooks::cancel_pending_permissions_for_tab(&tab.id);
        PENDING_HISTORY_TABS.with(|cell| {
            cell.borrow_mut().remove(&tab.id);
        });
        let was_active = self.tab_state.active_tab_id.as_deref() == Some(tab.id.as_str());
        let broke_split = self.tab_state.split_view.enabled
            && (self.tab_state.split_view.left_tab_id.as_deref() == Some(tab.id.as_str())
                || self.tab_state.split_view.right_tab_id.as_deref() == Some(tab.id.as_str()));
        if self
            .vault_ui
            .pending_password_prompt
            .as_ref()
            .is_some_and(|p| p.tab_id == tab.id)
        {
            self.clear_pending_password_prompt();
        }
        self.vault_ui.password_form_tabs.remove(&tab.id);
        self.security.tab_certificates.remove(&tab.id);
        self.tab_state.tab_media_states.remove(&tab.id);
        self.tab_state.tab_nav_history.remove(&tab.id);
        self.tab_state.pending_suspend_tabs.remove(&tab.id);
        self.tab_state.tab_visual_state.remove(&tab.id);
        self.remove_tab_webview(&tab.id);

        if !tab.is_private
            && !tab.url.starts_with(INTERNAL_PROTOCOL)
            && !is_url_forgetful(&tab.url, forgetful_domains)
        {
            self.tab_state.closed_tabs.insert(
                0,
                aether_core::models::ClosedTabEntry {
                    url: tab.url.clone(),
                    title: tab.title.clone(),
                    favicon: tab.favicon.clone(),
                    workspace_id: tab.workspace_id.clone(),
                    group_id: tab.group_id.clone(),
                    is_pinned: tab.is_pinned,
                    closed_at: now,
                },
            );
        }
        (was_active, tab.is_private, broke_split)
    }

    fn finalize_workspace_after_batch_close(
        &mut self,
        active_ws: String,
        closed_active: bool,
        active_idx_before: Option<usize>,
        window: &Window,
    ) {
        let ws_is_private = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == active_ws)
            .map(|w| w.is_private)
            .unwrap_or(false);
        if closed_active {
            self.emit("event:status-bar-text", json!({ "text": "" }));
            if let Some(next_id) =
                select_next_active_tab_after_batch_close(&self.tabs, &active_ws, active_idx_before)
            {
                self.activate_tab(&next_id, window);
            } else {
                self.create_tab(
                    None,
                    Some(active_ws),
                    None,
                    true,
                    false,
                    Some(ws_is_private),
                    None,
                    window,
                );
            }
        } else if !self.tabs.iter().any(|t| t.workspace_id == active_ws) {
            self.create_tab(
                None,
                Some(active_ws),
                None,
                true,
                false,
                Some(ws_is_private),
                None,
                window,
            );
        } else {
            self.layout_webviews(window);
            self.emit_tabs_now();
            self.persist_session();
        }
    }

    pub(super) fn handle_ipc_tab_lifecycle(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "app:get-snapshot" => {
                let mut val = json!(self.snapshot(window));
                let bootstrap = self.build_bootstrap_bundle();
                let folders_with_live = self.runtime.folders_with_live_items_json();
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("tabFolders".into(), folders_with_live);
                    obj.insert(
                        "uncleanShutdown".into(),
                        json!(self.session.unclean_shutdown),
                    );
                    obj.insert("bootstrap".into(), bootstrap);
                }
                Ok(val)
            }
            "tab:create" => Ok(self.handle_tab_create_ipc(args, window)),
            "tab:close" => {
                self.close_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tabs:close-many" => {
                let ids = parse_tab_ids_arg(args);
                Ok(json!(self.close_tabs_batch(&ids, window)))
            }
            "tabs:close-to-right" => {
                let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.tab_state.active_tab_id.clone())
                        .unwrap_or_default()
                } else {
                    let s = arg_str(args, 0);
                    if s.is_empty() {
                        self.tab_state.active_tab_id.clone().unwrap_or_default()
                    } else {
                        s
                    }
                };
                Ok(json!(self.close_tabs_to_right(&id, window)))
            }
            "tab:activate" => {
                self.activate_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tab:reopen-closed" => Ok(self.handle_tab_reopen_closed(window)),
            "tab:duplicate" => {
                let id = arg_str(args, 0);
                if let Some(src) = self.tabs.iter().find(|t| t.id == id).cloned() {
                    Ok(json!(self.create_tab(
                        Some(src.url),
                        Some(src.workspace_id),
                        src.group_id,
                        true,
                        false,
                        Some(src.is_private),
                        Some(src.id),
                        window
                    )))
                } else {
                    Ok(Value::Null)
                }
            }
            "tab:pin-toggle" => {
                let id = arg_str(args, 0);
                let updated = toggle_pin_and_reposition(&mut self.tabs, &id).map(|mut t| {
                    if t.is_pinned {
                        if t.pin_tier == "none" || t.pin_tier.trim().is_empty() {
                            t.pin_tier = "workspace".into();
                        }
                    } else {
                        t.pin_tier = "none".into();
                        t.essential_container_id = None;
                    }
                    if let Some(live) = self.tabs.iter_mut().find(|x| x.id == t.id) {
                        live.pin_tier = t.pin_tier.clone();
                        live.essential_container_id = t.essential_container_id.clone();
                    }
                    t
                });
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:set-pin-tier" => {
                let obj = args.first().and_then(|v| v.as_object());
                let id = obj
                    .and_then(|o| {
                        o.get("tabId")
                            .or_else(|| o.get("id"))
                            .and_then(|v| v.as_str())
                    })
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 0));
                let tier = obj
                    .and_then(|o| {
                        o.get("pinTier")
                            .or_else(|| o.get("tier"))
                            .and_then(|v| v.as_str())
                    })
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 1));
                let normalized = match tier.trim() {
                    "essential" | "workspace" | "none" => tier.trim().to_string(),
                    other => {
                        return Some(Err(format!("Invalid pin tier: {other}")));
                    }
                };
                let container_id = obj
                    .and_then(|o| o.get("essentialContainerId").and_then(|v| v.as_str()))
                    .map(String::from);
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.pin_tier = normalized.clone();
                    t.is_pinned = normalized != "none";
                    if normalized == "essential" {
                        if let Some(cid) = container_id {
                            t.essential_container_id = Some(cid);
                        }
                    } else {
                        t.essential_container_id = None;
                    }
                    t.clone()
                });
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:set-folder" => {
                let obj = args.first().and_then(|v| v.as_object());
                let id = obj
                    .and_then(|o| {
                        o.get("tabId")
                            .or_else(|| o.get("id"))
                            .and_then(|v| v.as_str())
                    })
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 0));
                let folder_id = obj
                    .and_then(|o| o.get("folderId").and_then(|v| v.as_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| {
                        let s = arg_str(args, 1);
                        (!s.trim().is_empty()).then_some(s)
                    });
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.folder_id = folder_id.clone();
                    t.clone()
                });
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:mute-toggle" => {
                let id = arg_str(args, 0);
                let mut muted = false;
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.is_muted = !t.is_muted;
                    muted = t.is_muted;
                    t.clone()
                });
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::set_webview_muted(wv, muted);
                }
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:reorder" | "tabs:reorder" => {
                let from_id = arg_str(args, 0);
                let place_after = args.get(2).and_then(|v| v.as_bool()).unwrap_or(false);
                let changed = if let Some(to_id) = args.get(1).and_then(|v| v.as_str()) {
                    reorder_tab_in_list(&mut self.tabs, &from_id, Ok(to_id), place_after)
                } else if let Some(to_idx) =
                    args.get(1).and_then(|v| v.as_u64()).map(|n| n as usize)
                {
                    reorder_tab_in_list(&mut self.tabs, &from_id, Err(to_idx), place_after)
                } else {
                    false
                };
                if changed {
                    self.emit_tabs_now();
                    self.persist_session();
                }
                Ok(Value::Null)
            }
            "tab:detach-to-window" => self.handle_tab_detach_to_window_ipc(args, window),
            "tab:drag-hover" => {
                let active = args.first().and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(source_window_id) = self.window_id {
                    let _ = self.proxy.send_event(UserEvent::DragTabHover {
                        source_window_id,
                        active,
                    });
                }
                Ok(Value::Null)
            }
            "tabs:get-closed" => Ok(json!(self.tab_state.closed_tabs)),
            _ => return None,
        };
        Some(res)
    }

    fn handle_tab_create_ipc(&mut self, args: &[Value], window: &Window) -> Value {
        let opts = args.first().cloned().unwrap_or(json!({}));
        let url = opts.get("url").and_then(|v| v.as_str()).map(String::from);
        let ws_id = opts
            .get("workspaceId")
            .and_then(|v| v.as_str())
            .map(String::from);
        let grp_id = opts
            .get("groupId")
            .and_then(|v| v.as_str())
            .map(String::from);
        let activate = opts
            .get("activate")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let is_pinned = opts
            .get("isPinned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let is_private = opts.get("isPrivate").and_then(|v| v.as_bool());
        let parent_tab_id = opts
            .get("parentTabId")
            .and_then(|v| v.as_str())
            .map(String::from);
        json!(self.create_tab(
            url,
            ws_id,
            grp_id,
            activate,
            is_pinned,
            is_private,
            parent_tab_id,
            window
        ))
    }

    fn handle_tab_reopen_closed(&mut self, window: &Window) -> Value {
        let Some(entry) = self.tab_state.closed_tabs.first().cloned() else {
            return Value::Null;
        };
        self.tab_state.closed_tabs.remove(0);
        let target_ws = if self
            .tab_state
            .workspaces
            .iter()
            .any(|w| w.id == entry.workspace_id)
        {
            entry.workspace_id
        } else {
            self.tab_state.active_workspace_id.clone()
        };
        let valid_group = entry.group_id.filter(|gid| {
            self.tab_state
                .tab_groups
                .iter()
                .any(|g| g.id == *gid && g.workspace_id == target_ws)
        });
        json!(self.create_tab(
            Some(entry.url),
            Some(target_ws),
            valid_group,
            true,
            entry.is_pinned,
            Some(false),
            None,
            window,
        ))
    }

    fn handle_tab_detach_to_window_ipc(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let (tab_id, screen_pos) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            let tid = obj
                .get("tabId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let sx = obj
                .get("screenX")
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            let sy = obj
                .get("screenY")
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            (tid, sx.zip(sy))
        } else {
            let tid = arg_str(args, 0);
            let pos_obj = args.get(1).and_then(|v| v.as_object());
            let sx = pos_obj
                .and_then(|o| o.get("screenX"))
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            let sy = pos_obj
                .and_then(|o| o.get("screenY"))
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            (tid, sx.zip(sy))
        };
        self.detach_tab_to_window(&tab_id, screen_pos, window)
            .map(|ok| json!({ "ok": ok }))
    }
}
