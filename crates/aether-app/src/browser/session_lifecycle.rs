//! Browser engine window/session lifecycle, snapshot generation, and batched event flushing.

use super::{
    check_chrome_theme_transition, clear_active_proxy_file_if_owned, forgetful, BrowserEngine,
    DetachedWindowPayload, COALESCE_WINDOW, SESSION_SAVE_DEBOUNCE,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{now_millis, BrowserSnapshot, ClosedTabEntry, Tab, INTERNAL_PROTOCOL};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;
use tao::window::{Window, WindowId};

#[derive(Debug, Clone)]
struct LastEmittedTabsState {
    tabs: Vec<Tab>,
    active_tab_id: Option<String>,
    active_workspace_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TabBroadcastAction {
    /// Tab list, active tab, and active workspace are identical to the previous broadcast.
    Noop,
    /// Single-tab metadata-only update (same membership, order, active tab, workspace, and
    /// structural fields): emit lightweight `event:tab-patch`.
    Patch {
        tab_id: String,
        patch: Map<String, Value>,
    },
    /// Structural change (first emit, create/close/reorder, workspace/active switch, navigation,
    /// group/island/pin/folder edit, or multi-tab change): emit full `event:tabs-updated`.
    Full,
}

enum SingleTabDiff {
    Unchanged,
    Patch(Map<String, Value>),
    RequiresFull,
}

#[inline]
fn same_f32(a: f32, b: f32) -> bool {
    (a == 0.0 && b == 0.0) || a.to_bits() == b.to_bits()
}

#[inline]
fn same_f64(a: f64, b: f64) -> bool {
    (a == 0.0 && b == 0.0) || a.to_bits() == b.to_bits()
}

/// Compile-time-exhaustive field diff between two versions of the same tab (`prev.id == next.id`).
fn diff_single_tab_metadata(prev: &Tab, next: &Tab) -> SingleTabDiff {
    let Tab {
        id: _,
        url: prev_url,
        title: prev_title,
        favicon: prev_favicon,
        is_loading: prev_is_loading,
        can_go_back: prev_can_go_back,
        can_go_forward: prev_can_go_forward,
        is_pinned: prev_is_pinned,
        is_muted: prev_is_muted,
        is_audible: prev_is_audible,
        is_hibernated: prev_is_hibernated,
        group_id: prev_group_id,
        workspace_id: prev_workspace_id,
        memory_kb: prev_memory_kb,
        cpu_percent: prev_cpu_percent,
        last_active_at: prev_last_active_at,
        is_private: prev_is_private,
        zoom_factor: prev_zoom_factor,
        scroll_y: prev_scroll_y,
        blocked_count: prev_blocked_count,
        parent_tab_id: prev_parent_tab_id,
        island_id: prev_island_id,
        is_suspended: prev_is_suspended,
        media_paused: prev_media_paused,
        is_pip: prev_is_pip,
        thumbnail_url: prev_thumbnail_url,
        pin_tier: prev_pin_tier,
        essential_container_id: prev_essential_container_id,
        folder_id: prev_folder_id,
        last_touched_at: prev_last_touched_at,
    } = prev;
    let Tab {
        id: _,
        url: next_url,
        title: next_title,
        favicon: next_favicon,
        is_loading: next_is_loading,
        can_go_back: next_can_go_back,
        can_go_forward: next_can_go_forward,
        is_pinned: next_is_pinned,
        is_muted: next_is_muted,
        is_audible: next_is_audible,
        is_hibernated: next_is_hibernated,
        group_id: next_group_id,
        workspace_id: next_workspace_id,
        memory_kb: next_memory_kb,
        cpu_percent: next_cpu_percent,
        last_active_at: next_last_active_at,
        is_private: next_is_private,
        zoom_factor: next_zoom_factor,
        scroll_y: next_scroll_y,
        blocked_count: next_blocked_count,
        parent_tab_id: next_parent_tab_id,
        island_id: next_island_id,
        is_suspended: next_is_suspended,
        media_paused: next_media_paused,
        is_pip: next_is_pip,
        thumbnail_url: next_thumbnail_url,
        pin_tier: next_pin_tier,
        essential_container_id: next_essential_container_id,
        folder_id: next_folder_id,
        last_touched_at: next_last_touched_at,
    } = next;

    // Structural fields affect workspace/island/group/pin/translate-state partitioning -> full sync.
    if prev_url != next_url
        || prev_workspace_id != next_workspace_id
        || prev_group_id != next_group_id
        || prev_island_id != next_island_id
        || prev_is_pinned != next_is_pinned
        || prev_is_private != next_is_private
        || prev_parent_tab_id != next_parent_tab_id
        || prev_pin_tier != next_pin_tier
        || prev_essential_container_id != next_essential_container_id
        || prev_folder_id != next_folder_id
    {
        return SingleTabDiff::RequiresFull;
    }

    let mut patch = Map::new();
    if prev_title != next_title {
        patch.insert("title".into(), json!(next_title));
    }
    if prev_favicon != next_favicon {
        patch.insert("favicon".into(), json!(next_favicon));
    }
    if prev_is_loading != next_is_loading {
        patch.insert("isLoading".into(), json!(next_is_loading));
    }
    if prev_can_go_back != next_can_go_back {
        patch.insert("canGoBack".into(), json!(next_can_go_back));
    }
    if prev_can_go_forward != next_can_go_forward {
        patch.insert("canGoForward".into(), json!(next_can_go_forward));
    }
    if prev_is_muted != next_is_muted {
        patch.insert("isMuted".into(), json!(next_is_muted));
    }
    if prev_is_audible != next_is_audible {
        patch.insert("isAudible".into(), json!(next_is_audible));
    }
    if prev_is_hibernated != next_is_hibernated {
        patch.insert("isHibernated".into(), json!(next_is_hibernated));
    }
    if prev_memory_kb != next_memory_kb {
        patch.insert("memoryKB".into(), json!(next_memory_kb));
    }
    if !same_f32(*prev_cpu_percent, *next_cpu_percent) {
        patch.insert("cpuPercent".into(), json!(next_cpu_percent));
    }
    if prev_last_active_at != next_last_active_at {
        patch.insert("lastActiveAt".into(), json!(next_last_active_at));
    }
    if !same_f64(*prev_zoom_factor, *next_zoom_factor) {
        patch.insert("zoomFactor".into(), json!(next_zoom_factor));
    }
    if prev_scroll_y != next_scroll_y {
        match next_scroll_y {
            Some(v) => {
                patch.insert("scrollY".into(), json!(v));
            }
            None => return SingleTabDiff::RequiresFull,
        }
    }
    if prev_blocked_count != next_blocked_count {
        match next_blocked_count {
            Some(v) => {
                patch.insert("blockedCount".into(), json!(v));
            }
            None => return SingleTabDiff::RequiresFull,
        }
    }
    if prev_is_suspended != next_is_suspended {
        patch.insert("isSuspended".into(), json!(next_is_suspended));
    }
    if prev_media_paused != next_media_paused {
        patch.insert("mediaPaused".into(), json!(next_media_paused));
    }
    if prev_is_pip != next_is_pip {
        patch.insert("isPip".into(), json!(next_is_pip));
    }
    if prev_thumbnail_url != next_thumbnail_url {
        match next_thumbnail_url {
            Some(v) => {
                patch.insert("thumbnailUrl".into(), json!(v));
            }
            None => return SingleTabDiff::RequiresFull,
        }
    }
    if prev_last_touched_at != next_last_touched_at {
        patch.insert("lastTouchedAt".into(), json!(next_last_touched_at));
    }

    if patch.is_empty() {
        SingleTabDiff::Unchanged
    } else {
        SingleTabDiff::Patch(patch)
    }
}

pub(crate) fn diff_tabs_broadcast(
    prev: Option<&[Tab]>,
    prev_active_tab_id: Option<&str>,
    prev_active_workspace_id: Option<&str>,
    next_tabs: &[Tab],
    next_active_tab_id: Option<&str>,
    next_active_workspace_id: &str,
) -> TabBroadcastAction {
    let Some(prev_tabs) = prev else {
        return TabBroadcastAction::Full;
    };
    if prev_active_tab_id != next_active_tab_id
        || prev_active_workspace_id != Some(next_active_workspace_id)
        || prev_tabs.len() != next_tabs.len()
    {
        return TabBroadcastAction::Full;
    }

    let mut single_change: Option<(String, Map<String, Value>)> = None;
    for (p, n) in prev_tabs.iter().zip(next_tabs.iter()) {
        if p.id != n.id {
            return TabBroadcastAction::Full;
        }
        match diff_single_tab_metadata(p, n) {
            SingleTabDiff::Unchanged => {}
            SingleTabDiff::RequiresFull => return TabBroadcastAction::Full,
            SingleTabDiff::Patch(patch) => {
                if single_change.is_some() {
                    return TabBroadcastAction::Full;
                }
                single_change = Some((n.id.clone(), patch));
            }
        }
    }

    match single_change {
        None => TabBroadcastAction::Noop,
        Some((tab_id, patch)) => TabBroadcastAction::Patch { tab_id, patch },
    }
}

thread_local! {
    static LAST_EMITTED_TABS: RefCell<HashMap<Option<WindowId>, LastEmittedTabsState>> =
        RefCell::new(HashMap::new());
}

fn record_last_emitted_tabs(
    window_id: Option<WindowId>,
    tabs: Vec<Tab>,
    active_tab_id: Option<String>,
    active_workspace_id: String,
) {
    LAST_EMITTED_TABS.with(|map| {
        map.borrow_mut().insert(
            window_id,
            LastEmittedTabsState {
                tabs,
                active_tab_id,
                active_workspace_id,
            },
        );
    });
}

fn clear_last_emitted_tabs(window_id: Option<WindowId>) {
    LAST_EMITTED_TABS.with(|map| {
        map.borrow_mut().remove(&window_id);
    });
}

impl BrowserEngine {
    pub fn merge_closed_tabs_from(&mut self, other_tabs: &[Tab]) {
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        for t in other_tabs.iter().rev() {
            if !t.is_private
                && !t.url.starts_with(INTERNAL_PROTOCOL)
                && !forgetful::is_url_forgetful(&t.url, &forgetful_domains)
            {
                self.tab_state.closed_tabs.insert(
                    0,
                    ClosedTabEntry {
                        url: t.url.clone(),
                        title: t.title.clone(),
                        favicon: t.favicon.clone(),
                        workspace_id: t.workspace_id.clone(),
                        group_id: t.group_id.clone(),
                        is_pinned: t.is_pinned,
                        closed_at: now_millis(),
                    },
                );
            }
        }
        self.tab_state.closed_tabs.truncate(super::MAX_CLOSED_TABS);
    }

    pub fn shutdown_window_only(&mut self, keep_private_profile_dir: bool) {
        self.shutdown_window_only_inner(keep_private_profile_dir, true);
    }

    pub fn shutdown_window_only_for_quit(&mut self, keep_private_profile_dir: bool) {
        self.shutdown_window_only_inner(keep_private_profile_dir, false);
    }

    pub(super) fn should_persist_session_on_window_only_shutdown(
        persist_session: bool,
        is_secondary_window: bool,
    ) -> bool {
        persist_session && !is_secondary_window
    }

    fn shutdown_window_only_inner(
        &mut self,
        keep_private_profile_dir: bool,
        persist_session: bool,
    ) {
        if self.session.shutdown_done {
            return;
        }
        self.session.shutdown_done = true;

        if Self::should_persist_session_on_window_only_shutdown(
            persist_session,
            self.is_secondary_window,
        ) {
            self.persist_session_now();
        } else {
            self.session.coalesce.session_dirty = false;
        }
        let all_tab_ids: Vec<String> = self.tabs.iter().map(|t| t.id.clone()).collect();
        self.burn_forgetful_origins_for_closing_tabs(&all_tab_ids);
        self.storage_lock().flush();

        self.drain_all_tab_webviews(&all_tab_ids);
        self.close_glance_webview();
        self.close_sidebar_webview_on_shutdown();
        self.tabs.clear();
        self.tab_state.tab_webviews.clear();
        self.security.pending_burn_webviews.clear();
        self.security.pending_burn_navigations.clear();
        self.runtime
            .unmount_partitions(self.security.mounted_partitions.drain());
        self.chrome.chrome_webview = None;
        clear_last_emitted_tabs(self.window_id);

        if !keep_private_profile_dir {
            self.cleanup_private_profile_with_mode(false);
        }
    }

    pub fn shutdown_cleanly(&mut self) {
        let is_primary = !self.is_secondary_window;
        self.shutdown_cleanly_inner(is_primary, is_primary);
    }

    pub fn shutdown_cleanly_for_quit(&mut self) {
        self.shutdown_cleanly_inner(false, true);
    }

    fn shutdown_cleanly_inner(&mut self, persist_session: bool, mark_clean_exit: bool) {
        if self.session.shutdown_done {
            return;
        }
        self.session.shutdown_done = true;

        if persist_session && !self.is_secondary_window {
            self.persist_session_now();
        } else {
            self.session.coalesce.session_dirty = false;
        }
        let all_tab_ids: Vec<String> = self.tabs.iter().map(|t| t.id.clone()).collect();
        self.burn_forgetful_origins_for_closing_tabs(&all_tab_ids);
        self.vault_lock().lock();
        self.runtime.flush_origin_zooms_if_dirty_sync();
        let data_dir = self.storage_lock().data_dir().to_path_buf();
        clear_active_proxy_file_if_owned(&data_dir, std::process::id());
        if mark_clean_exit {
            self.storage_lock().mark_session_clean_exit();
        } else {
            self.storage_lock().flush();
        }

        self.drain_all_tab_webviews(&all_tab_ids);
        self.close_glance_webview();
        self.close_sidebar_webview_on_shutdown();
        self.tabs.clear();
        self.tab_state.tab_webviews.clear();
        self.security.pending_burn_webviews.clear();
        self.security.pending_burn_navigations.clear();
        self.runtime
            .unmount_partitions(self.security.mounted_partitions.drain());
        self.chrome.chrome_webview = None;
        clear_last_emitted_tabs(self.window_id);

        // Release and wait for shared tab WebView2 environments to flush SQLite cookies/storage
        // and exit cleanly BEFORE shutting down the local tunnel or exiting the host process.
        self.cleanup_private_profile_with_mode(true);
        if let Some(ref tunnel) = self.tunnel {
            tunnel.shutdown();
        }
    }

    pub fn spawn_new_browser_window(
        &self,
        payload: &DetachedWindowPayload,
        source_window: &Window,
    ) -> Result<bool, String> {
        let mut clean_payload = payload.clone();
        if let Some(raw_url) = clean_payload.url.take() {
            clean_payload.url = self.sanitize_and_validate_url(raw_url);
        }
        if (clean_payload.width.is_none() || clean_payload.height.is_none())
            && !source_window.is_minimized()
        {
            let size = source_window.inner_size();
            if size.width > 0 && size.height > 0 {
                clean_payload.width.get_or_insert(size.width);
                clean_payload.height.get_or_insert(size.height);
            }
        }
        self.proxy
            .send_event(UserEvent::CreateWindow {
                payload: clean_payload,
                source_window_id: self.window_id,
            })
            .map_err(|e| format!("Failed to request in-process window: {e}"))?;
        Ok(true)
    }

    pub fn snapshot(&self, window: &Window) -> BrowserSnapshot {
        let shield_stats = self.shield.read().map(|s| s.stats()).unwrap_or_default();
        let locked_ws = self.locked_workspace_ids();
        let active_site_security = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .filter(|tab| !locked_ws.contains(tab.workspace_id.as_str()))
            .map(|tab| self.site_security_with_permissions(&tab.url, Some(&tab.id)));

        let settings = {
            let storage = self.storage_lock();
            let mut safe = storage.settings().redacted_for_ipc();
            safe.ai_api_key_configured = storage.has_ai_api_key();
            safe
        };

        let safe_tabs = self.redacted_tabs_for_ipc();
        record_last_emitted_tabs(
            self.window_id,
            safe_tabs.clone(),
            self.tab_state.active_tab_id.clone(),
            self.tab_state.active_workspace_id.clone(),
        );

        BrowserSnapshot {
            tabs: safe_tabs,
            active_tab_id: self.tab_state.active_tab_id.clone(),
            tab_groups: self.tab_state.tab_groups.clone(),
            tab_folders: self
                .runtime
                .tab_folders
                .lock()
                .map(|f| f.clone())
                .unwrap_or_default(),
            workspaces: self.tab_state.workspaces.clone(),
            active_workspace_id: self.tab_state.active_workspace_id.clone(),
            split_view: self.tab_state.split_view.clone(),
            settings,
            window_state: self.window_state(window),
            shield_stats,
            active_site_security,
        }
    }

    pub fn reset_tabs_broadcast_cache(&self) {
        clear_last_emitted_tabs(self.window_id);
    }

    pub(super) fn emit_tabs_now(&mut self) {
        self.session.coalesce.tabs_dirty = false;
        self.session.coalesce.last_tabs_emit = Instant::now();
        let safe_tabs = self.redacted_tabs_for_ipc();
        let action = LAST_EMITTED_TABS.with(|map| {
            let guard = map.borrow();
            let prev = guard.get(&self.window_id);
            diff_tabs_broadcast(
                prev.map(|s| s.tabs.as_slice()),
                prev.and_then(|s| s.active_tab_id.as_deref()),
                prev.map(|s| s.active_workspace_id.as_str()),
                &safe_tabs,
                self.tab_state.active_tab_id.as_deref(),
                &self.tab_state.active_workspace_id,
            )
        });
        match action {
            TabBroadcastAction::Noop => {}
            TabBroadcastAction::Patch { tab_id, patch } => {
                record_last_emitted_tabs(
                    self.window_id,
                    safe_tabs,
                    self.tab_state.active_tab_id.clone(),
                    self.tab_state.active_workspace_id.clone(),
                );
                self.emit(
                    "event:tab-patch",
                    json!({
                        "tabId": tab_id,
                        "patch": Value::Object(patch),
                    }),
                );
            }
            TabBroadcastAction::Full => {
                record_last_emitted_tabs(
                    self.window_id,
                    safe_tabs.clone(),
                    self.tab_state.active_tab_id.clone(),
                    self.tab_state.active_workspace_id.clone(),
                );
                self.emit(
                    "event:tabs-updated",
                    json!({
                        "tabs": safe_tabs,
                        "activeTabId": self.tab_state.active_tab_id,
                        "activeWorkspaceId": self.tab_state.active_workspace_id,
                    }),
                );
            }
        }
    }

    pub(super) fn emit_tabs_throttled(&mut self) {
        if self.session.coalesce.last_tabs_emit.elapsed() >= COALESCE_WINDOW {
            self.emit_tabs_now();
        } else {
            self.session.coalesce.tabs_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    pub(super) fn emit_and_broadcast_downloads_updated(&self) {
        let payload = json!(self
            .runtime
            .shared_downloads
            .lock()
            .map(|d| d.clone())
            .unwrap_or_default());
        self.emit("event:downloads-updated", payload.clone());
        let _ = self.proxy.send_event(UserEvent::BroadcastEvent {
            source_window_id: self.window_id,
            channel: "event:downloads-updated".to_string(),
            payload,
        });
    }

    pub(super) fn emit_downloads_throttled(&mut self) {
        if self.session.coalesce.last_downloads_emit.elapsed() >= COALESCE_WINDOW {
            self.session.coalesce.downloads_dirty = false;
            self.session.coalesce.last_downloads_emit = Instant::now();
            self.emit_and_broadcast_downloads_updated();
        } else {
            self.session.coalesce.downloads_dirty = true;
            self.mark_coalesced_dirty();
        }
    }

    pub fn flush_coalesced(&mut self) {
        if self.session.coalesce.shield_stats_dirty
            && self.session.coalesce.last_shield_emit.elapsed() >= COALESCE_WINDOW
        {
            self.emit_shield_stats_now();
        }
        if self.session.coalesce.tabs_dirty
            && self.session.coalesce.last_tabs_emit.elapsed() >= COALESCE_WINDOW
        {
            self.emit_tabs_now();
        }
        if self.session.coalesce.downloads_dirty
            && self.session.coalesce.last_downloads_emit.elapsed() >= COALESCE_WINDOW
        {
            self.session.coalesce.downloads_dirty = false;
            self.session.coalesce.last_downloads_emit = Instant::now();
            self.emit_and_broadcast_downloads_updated();
        }
        if self.session.coalesce.session_dirty
            && self.session.coalesce.last_session_persist.elapsed() >= SESSION_SAVE_DEBOUNCE
        {
            self.persist_session_now();
        }
        if self.chrome.pending_window_state.is_some()
            && self
                .chrome
                .last_window_state_emit
                .is_none_or(|ts| ts.elapsed() >= super::layout_chrome::WINDOW_STATE_RESIZE_THROTTLE)
        {
            if let Some(st) = self.chrome.pending_window_state.take() {
                self.chrome.last_window_state_emit = Some(Instant::now());
                self.chrome.last_window_state_flags =
                    Some((st.is_maximized, st.is_full_screen, st.is_focused));
                self.emit("event:window-state-updated", json!(st));
            }
        }
        self.session.coalesce.local_dirty = self.session.coalesce.shield_stats_dirty
            || self.session.coalesce.tabs_dirty
            || self.session.coalesce.downloads_dirty
            || self.session.coalesce.session_dirty
            || self.chrome.pending_window_state.is_some();
    }

    pub(super) fn clear_pending_password_prompt(&mut self) {
        if self.vault_ui.pending_password_prompt.take().is_some() {
            self.emit("event:vault-password-prompt", Value::Null);
        }
    }

    pub(super) fn sync_scheduled_themes_if_changed(&mut self) {
        let active_effective =
            self.effective_theme_for_workspace(&self.tab_state.active_workspace_id);
        if let Some(next_chrome) = check_chrome_theme_transition(
            &mut self.chrome.last_applied_chrome_theme,
            &active_effective,
        ) {
            for (tid, wv) in &self.tab_state.tab_webviews {
                let ws_theme = self
                    .tabs
                    .iter()
                    .find(|t| &t.id == tid)
                    .map(|t| self.effective_theme_for_workspace(&t.workspace_id))
                    .unwrap_or_else(|| next_chrome.clone());
                webview2_hooks::set_preferred_color_scheme(wv, &ws_theme);
            }
            if let Some(window_id) = self.window_id {
                let _ = self.proxy.send_event(UserEvent::ThemeChanged {
                    window_id,
                    theme: next_chrome.clone(),
                });
            }
            self.emit(
                "event:chrome-theme-changed",
                json!({ "theme": next_chrome }),
            );
        }
    }

    pub fn save_multi_window_session_from(&self, other_engines: &[&BrowserEngine]) {
        self.save_multi_window_session_inner(other_engines, false);
    }

    pub fn save_multi_window_session_for_quit(&self, all_engines: &[&BrowserEngine]) {
        self.save_multi_window_session_inner(all_engines, true);
    }

    fn save_multi_window_session_inner(
        &self,
        other_engines: &[&BrowserEngine],
        allow_secondary: bool,
    ) {
        if self.is_secondary_window && !allow_secondary {
            return;
        }
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let mut engines: Vec<&BrowserEngine> = Vec::with_capacity(other_engines.len() + 1);
        if !other_engines.iter().any(|e| std::ptr::eq(*e, self)) {
            engines.push(self);
        }
        engines.extend_from_slice(other_engines);
        let session = super::ipc_data::build_session_data(self, &engines, &forgetful_domains, 25);
        let mut storage = self.storage_lock();
        if let Err(err) = storage.save_session(session) {
            eprintln!(
                "[aether] failed to save multi-window session to {}: {err}",
                storage.data_dir().join("session.json").display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ipc_data::{build_session_data_from_parts, SessionBuildInput};
    use aether_core::models::{default_workspaces, SplitViewState, Tab};
    use aether_core::storage::StorageManager;

    fn mk_tab(id: &str, url: &str, is_private: bool) -> Tab {
        Tab {
            id: id.into(),
            url: url.into(),
            title: id.into(),
            favicon: String::new(),
            workspace_id: "ws-default".into(),
            group_id: None,
            island_id: None,
            is_pinned: false,
            is_private,
            is_loading: false,
            is_audible: false,
            is_muted: false,
            is_pip: false,
            is_hibernated: false,
            is_suspended: false,
            media_paused: false,
            can_go_back: false,
            can_go_forward: false,
            zoom_factor: 1.0,
            last_active_at: 0,
            memory_kb: 0,
            cpu_percent: 0.0,
            blocked_count: None,
            parent_tab_id: None,
            scroll_y: None,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        }
    }

    #[test]
    fn demoted_primary_window_cannot_overwrite_survivor_session_on_close() {
        let dir =
            std::env::temp_dir().join(format!("aether-demote-session-{}", uuid::Uuid::new_v4()));
        let mut storage = StorageManager::new(dir.clone());
        let workspaces = default_workspaces();
        let split_view = SplitViewState::default();
        let primary_tabs = vec![mk_tab("t-closing", "https://closing.example", false)];
        let survivor_tabs = vec![mk_tab("t-survivor", "https://survivor.example", false)];

        // Simulate promote_primary_if_needed: survivor becomes primary and writes session.json.
        let mut closing_is_secondary = false;
        let mut survivor_is_secondary = true;
        assert!(!closing_is_secondary && survivor_is_secondary);
        closing_is_secondary = true;
        survivor_is_secondary = false;

        let survivor_session = build_session_data_from_parts(SessionBuildInput {
            active_workspace_id: "ws-default",
            active_tab_id: Some("t-survivor"),
            split_view: &split_view,
            workspaces: &workspaces,
            tab_groups: &[],
            primary_closed_tabs: &[],
            primary_tabs: &survivor_tabs,
            window_tab_lists: &[survivor_tabs.as_slice()],
            forgetful_domains: &[],
            closed_limit: 25,
        });
        storage.save_session(survivor_session).unwrap();

        // Demoted closing primary must skip persisting its own tabs during shutdown_window_only.
        let closing_should_persist =
            super::BrowserEngine::should_persist_session_on_window_only_shutdown(
                true,
                closing_is_secondary,
            );
        assert!(!closing_should_persist);
        assert!(!survivor_is_secondary);
        assert!(
            super::BrowserEngine::should_persist_session_on_window_only_shutdown(
                true,
                survivor_is_secondary,
            )
        );
        if closing_should_persist {
            let clobber = build_session_data_from_parts(SessionBuildInput {
                active_workspace_id: "ws-default",
                active_tab_id: Some("t-closing"),
                split_view: &split_view,
                workspaces: &workspaces,
                tab_groups: &[],
                primary_closed_tabs: &[],
                primary_tabs: &primary_tabs,
                window_tab_lists: &[primary_tabs.as_slice()],
                forgetful_domains: &[],
                closed_limit: 25,
            });
            storage.save_session(clobber).unwrap();
        }
        storage.flush();
        drop(storage);

        let reloaded = StorageManager::new(dir.clone());
        let saved = reloaded.session().expect("survivor session persisted");
        let urls: Vec<&str> = saved.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, vec!["https://survivor.example"]);
        assert_eq!(saved.active_tab_id.as_deref(), Some("t-survivor"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_window_quit_session_preserves_all_windows_and_excludes_private_and_forgetful() {
        let dir =
            std::env::temp_dir().join(format!("aether-multiwin-session-{}", uuid::Uuid::new_v4()));
        let mut storage = StorageManager::new(dir.clone());
        storage.mark_session_active();

        let win1_tabs = vec![
            mk_tab("t1", "https://example.com", false),
            mk_tab("t-priv", "https://secret.example", true),
        ];
        let win2_tabs = vec![
            mk_tab("t2", "https://rust-lang.org", false),
            mk_tab("t-forget", "https://bank.example/login", false),
        ];
        let workspaces = default_workspaces();
        let forgetful = vec!["bank.example".to_string()];

        let split_view = SplitViewState::default();
        let session = build_session_data_from_parts(SessionBuildInput {
            active_workspace_id: "ws-default",
            active_tab_id: Some("t1"),
            split_view: &split_view,
            workspaces: &workspaces,
            tab_groups: &[],
            primary_closed_tabs: &[],
            primary_tabs: &win1_tabs,
            window_tab_lists: &[win1_tabs.as_slice(), win2_tabs.as_slice()],
            forgetful_domains: &forgetful,
            closed_limit: 25,
        });
        storage.save_session(session).unwrap();
        storage.mark_session_clean_exit();

        let reloaded = StorageManager::new(dir.clone());
        assert!(!reloaded.was_unclean_shutdown());
        let saved = reloaded.session().expect("multi-window session saved");
        let urls: Vec<&str> = saved.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, vec!["https://example.com", "https://rust-lang.org"]);
        assert_eq!(saved.active_tab_id.as_deref(), Some("t1"));
        assert!(!saved.unclean_shutdown);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn diff_tabs_broadcast_emits_delta_patch_for_metadata_and_full_for_structural_changes() {
        use super::{diff_tabs_broadcast, TabBroadcastAction};
        use serde_json::json;

        let t1 = mk_tab("t1", "https://example.com", false);
        let t2 = mk_tab("t2", "https://rust-lang.org", false);
        let base = vec![t1.clone(), t2.clone()];

        // First emit (no cached state) -> Full
        assert_eq!(
            diff_tabs_broadcast(None, None, None, &base, Some("t1"), "ws-default"),
            TabBroadcastAction::Full
        );

        // Identical state -> Noop (zero wasted IPC serialization)
        assert_eq!(
            diff_tabs_broadcast(
                Some(&base),
                Some("t1"),
                Some("ws-default"),
                &base,
                Some("t1"),
                "ws-default",
            ),
            TabBroadcastAction::Noop
        );

        // Single-tab rapid load metadata update -> compact Patch containing ONLY changed fields
        let mut meta_next = base.clone();
        meta_next[0].title = "Example — Loaded".into();
        meta_next[0].is_loading = true;
        meta_next[0].favicon = "https://example.com/favicon.ico".into();
        meta_next[0].is_audible = true;
        meta_next[0].can_go_back = true;
        meta_next[0].blocked_count = Some(7);
        match diff_tabs_broadcast(
            Some(&base),
            Some("t1"),
            Some("ws-default"),
            &meta_next,
            Some("t1"),
            "ws-default",
        ) {
            TabBroadcastAction::Patch { tab_id, patch } => {
                assert_eq!(tab_id, "t1");
                assert_eq!(patch.len(), 6);
                assert_eq!(patch.get("title"), Some(&json!("Example — Loaded")));
                assert_eq!(patch.get("isLoading"), Some(&json!(true)));
                assert_eq!(
                    patch.get("favicon"),
                    Some(&json!("https://example.com/favicon.ico"))
                );
                assert_eq!(patch.get("isAudible"), Some(&json!(true)));
                assert_eq!(patch.get("canGoBack"), Some(&json!(true)));
                assert_eq!(patch.get("blockedCount"), Some(&json!(7)));
            }
            other => panic!("expected Patch, got {other:?}"),
        }

        // Clearing an Option metadata field (Some -> None) falls back to Full to avoid null drift
        let mut cleared_opt = meta_next.clone();
        cleared_opt[0].blocked_count = None;
        assert_eq!(
            diff_tabs_broadcast(
                Some(&meta_next),
                Some("t1"),
                Some("ws-default"),
                &cleared_opt,
                Some("t1"),
                "ws-default",
            ),
            TabBroadcastAction::Full
        );

        // Active tab switch -> Full
        assert_eq!(
            diff_tabs_broadcast(
                Some(&base),
                Some("t1"),
                Some("ws-default"),
                &base,
                Some("t2"),
                "ws-default",
            ),
            TabBroadcastAction::Full
        );

        // Workspace switch -> Full
        assert_eq!(
            diff_tabs_broadcast(
                Some(&base),
                Some("t1"),
                Some("ws-default"),
                &base,
                Some("t1"),
                "ws-work",
            ),
            TabBroadcastAction::Full
        );

        // Tab creation / removal / reorder -> Full
        let mut created = base.clone();
        created.push(mk_tab("t3", "https://github.com", false));
        assert_eq!(
            diff_tabs_broadcast(
                Some(&base),
                Some("t1"),
                Some("ws-default"),
                &created,
                Some("t1"),
                "ws-default",
            ),
            TabBroadcastAction::Full
        );
        let reordered = vec![t2.clone(), t1.clone()];
        assert_eq!(
            diff_tabs_broadcast(
                Some(&base),
                Some("t1"),
                Some("ws-default"),
                &reordered,
                Some("t1"),
                "ws-default",
            ),
            TabBroadcastAction::Full
        );

        // Group / pin / URL structural change -> Full
        let mut grouped = base.clone();
        grouped[0].group_id = Some("grp-1".into());
        assert_eq!(
            diff_tabs_broadcast(
                Some(&base),
                Some("t1"),
                Some("ws-default"),
                &grouped,
                Some("t1"),
                "ws-default",
            ),
            TabBroadcastAction::Full
        );
        let mut navigated = base.clone();
        navigated[0].url = "https://docs.rs".into();
        assert_eq!(
            diff_tabs_broadcast(
                Some(&base),
                Some("t1"),
                Some("ws-default"),
                &navigated,
                Some("t1"),
                "ws-default",
            ),
            TabBroadcastAction::Full
        );

        // Multiple tabs updated simultaneously -> Full
        let mut two_changed = base.clone();
        two_changed[0].title = "A".into();
        two_changed[1].title = "B".into();
        assert_eq!(
            diff_tabs_broadcast(
                Some(&base),
                Some("t1"),
                Some("ws-default"),
                &two_changed,
                Some("t1"),
                "ws-default",
            ),
            TabBroadcastAction::Full
        );
    }
}
