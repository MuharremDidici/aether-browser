//! Multi-window panic burn execution and cross-window tab redocking helpers.

use super::{emit_to_chrome, resolve_ipc_in_chrome, WindowManagerState};
use crate::browser::{self, BrowserEngine};
use crate::webview2_hooks;
use std::collections::{HashMap, HashSet};
use tao::window::WindowId;

impl WindowManagerState {
    pub fn execute_panic_burn(&mut self, origin_window_id: WindowId, ipc_id: &str) {
        let vault_status = {
            let mut vault = self.runtime.vault.lock().unwrap_or_else(|e| e.into_inner());
            vault.lock();
            vault.status()
        };
        let vault_status_json = serde_json::json!(vault_status);

        webview2_hooks::security_cert::clear_all_temp_cert_bypasses();
        webview2_hooks::cancel_all_downloads();
        webview2_hooks::navigation_gate::clear_bounce_tracker();
        if let Some(ref tunnel) = self.runtime.tunnel {
            tunnel.flush_dns_cache();
            let _ = tunnel.rotate_tor_circuit();
        }
        crate::assets::clear_tab_thumbnails();
        crate::assets::clear_favicon_cache();
        {
            let mut storage = self
                .runtime
                .storage
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            storage.clear_history_since(None);
            if let Err(err) = storage.save_downloads(Vec::new()) {
                eprintln!(
                    "[aether] failed to clear downloads in {} during panic burn: {err}",
                    storage.data_dir().join("downloads.json").display()
                );
            }
            storage.clear_permissions(None);
            let boost_origins: Vec<String> = storage.list_boost_configs().into_keys().collect();
            for origin in boost_origins {
                storage.delete_boost(&origin);
            }
        }
        if let Ok(mut map) = self.runtime.permissions_map.lock() {
            map.clear();
        }
        {
            let _zoom_save_guard = self
                .runtime
                .origin_zooms_save_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Ok(mut zooms) = self.runtime.origin_zooms.lock() {
                zooms.clear();
            }
            self.runtime
                .origin_zooms_dirty
                .store(false, std::sync::atomic::Ordering::Release);
            let zoom_path = self.runtime.data_dir.join("zoom-levels.json");
            if let Err(err) =
                aether_core::storage::write_json_atomic(&zoom_path, &HashMap::<String, f64>::new())
            {
                eprintln!(
                    "[aether] failed to clear zoom levels in {} during panic burn: {err}",
                    zoom_path.display()
                );
            }
        }
        if let Ok(mut boosts) = self.runtime.boost_css_map.lock() {
            boosts.clear();
        }
        if let Ok(mut live_items) = self.runtime.live_folder_items.lock() {
            live_items.clear();
        }
        let sync_data_dir = self.runtime.data_dir.clone();
        browser::wipe_sync_and_vault_hello_once(&sync_data_dir);
        crate::translator::clear_translation_cache();
        browser::cancel_all_pilot_runs();

        let mut all_cleared: HashSet<String> = HashSet::new();
        let mut all_mounted: HashSet<String> = HashSet::new();
        for bw in self.windows.values_mut() {
            let cleared = bw
                .engine
                .panic_burn_window_phase1(&bw.window, &vault_status_json);
            all_cleared.extend(cleared);
            all_mounted.extend(bw.engine.mounted_workspace_partitions());
        }

        let mut unmounted_set: HashSet<String> = HashSet::new();
        for bw in self.windows.values_mut() {
            let list = bw
                .engine
                .queue_panic_burn_for_unmounted(&all_cleared, &all_mounted);
            unmounted_set.extend(list);
        }
        let unmounted: Vec<String> = unmounted_set.into_iter().collect();
        browser::spawn_unmounted_partition_wipes(&self.runtime.data_dir, &unmounted);

        for bw in self.windows.values_mut() {
            bw.engine.panic_burn_window_phase2(&bw.window);
        }

        let primary_wid = self
            .windows
            .iter()
            .find(|(_, bw)| !bw.engine.is_secondary_window)
            .map(|(&wid, _)| wid)
            .or_else(|| self.windows.keys().next().copied());
        if let Some(pwid) = primary_wid {
            let all_engines: Vec<&BrowserEngine> =
                self.windows.values().map(|bw| &bw.engine).collect();
            if let Some(primary) = self.windows.get(&pwid) {
                primary
                    .engine
                    .save_multi_window_session_for_quit(&all_engines);
            }
        }

        if let Some(bw) = self.windows.get(&origin_window_id) {
            resolve_ipc_in_chrome(
                &bw.chrome_webview,
                ipc_id,
                true,
                &serde_json::json!({ "ok": true }),
            );
        }
    }

    pub fn find_redock_target_window(
        &self,
        exclude_wid: WindowId,
        screen_x: i32,
        screen_y: i32,
    ) -> Option<(WindowId, f64)> {
        #[cfg(target_os = "windows")]
        let exclude_hwnd = {
            use tao::platform::windows::WindowExtWindows;
            self.windows
                .get(&exclude_wid)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0)
        };
        #[cfg(not(target_os = "windows"))]
        let exclude_hwnd = 0isize;

        #[cfg(target_os = "windows")]
        let candidates: Vec<(WindowId, isize)> = {
            use tao::platform::windows::WindowExtWindows;
            self.windows
                .iter()
                .filter(|(&wid, bw)| wid != exclude_wid && !bw.window.is_minimized())
                .map(|(&wid, bw)| (wid, bw.window.hwnd()))
                .collect()
        };
        #[cfg(not(target_os = "windows"))]
        let candidates: Vec<(WindowId, isize)> = Vec::new();

        let hwnds: Vec<isize> = candidates.iter().map(|(_, h)| *h).collect();
        let target_wid = if let Some(top_hwnd) =
            browser::find_topmost_window_at_point(screen_x, screen_y, exclude_hwnd, &hwnds)
        {
            candidates
                .iter()
                .find(|(_, h)| *h == top_hwnd)
                .map(|(w, _)| *w)
        } else {
            None
        }?;

        let bw = self.windows.get(&target_wid)?;
        let (cx, cy, cw, ch) = browser::get_window_client_screen_rect(&bw.window)?;
        let eff_scale = bw.engine.effective_chrome_scale(&bw.window, cw);
        let ratio = browser::compute_redock_drop_ratio(
            (screen_x, screen_y),
            (cx, cy, cw, ch),
            eff_scale,
            bw.engine.insets.left as f64,
        )?;
        Some((target_wid, ratio))
    }

    pub fn update_drop_preview(&mut self, next_target: Option<(WindowId, f64)>) {
        let next_wid = next_target.map(|(wid, _)| wid);
        if let Some(prev_wid) = self.active_drop_preview_window {
            if Some(prev_wid) != next_wid {
                if let Some(prev_bw) = self.windows.get(&prev_wid) {
                    emit_to_chrome(
                        &prev_bw.chrome_webview,
                        "event:tab-drop-preview",
                        &serde_json::json!({ "active": false }),
                    );
                }
            }
        }
        if let Some((wid, ratio)) = next_target {
            if let Some(bw) = self.windows.get(&wid) {
                emit_to_chrome(
                    &bw.chrome_webview,
                    "event:tab-drop-preview",
                    &serde_json::json!({ "active": true, "ratio": ratio }),
                );
                self.active_drop_preview_window = Some(wid);
            }
        } else {
            self.active_drop_preview_window = None;
        }
    }

    pub fn complete_single_tab_drop(&mut self, source_wid: WindowId, tab_id: &str) {
        self.update_drop_preview(None);
        let Some((cx, cy)) = browser::get_cursor_screen_pos() else {
            return;
        };
        let Some((target_wid, ratio)) = self.find_redock_target_window(source_wid, cx, cy) else {
            return;
        };
        let Some(live) = self
            .windows
            .get_mut(&source_wid)
            .and_then(|bw| bw.engine.extract_single_tab_for_redock(tab_id, &bw.window))
        else {
            return;
        };
        if let Some(target_bw) = self.windows.get_mut(&target_wid) {
            match target_bw
                .engine
                .adopt_redocked_live_tab(live, ratio, &target_bw.window)
            {
                Ok(()) => {
                    target_bw.window.set_focus();
                    target_bw.engine.on_window_focused();
                }
                Err((err, returned_live)) => {
                    eprintln!("[aether-tab-transfer] redock rejected: {err}");
                    if let Some(source_bw) = self.windows.get_mut(&source_wid) {
                        source_bw
                            .engine
                            .adopt_detached_live_tab(*returned_live, &source_bw.window);
                    }
                    return;
                }
            }
        } else {
            if let Some(source_bw) = self.windows.get_mut(&source_wid) {
                source_bw
                    .engine
                    .adopt_detached_live_tab(live, &source_bw.window);
            }
            return;
        }
        let should_close_source = self
            .windows
            .get(&source_wid)
            .map(|bw| bw.engine.tabs.is_empty())
            .unwrap_or(false);
        if should_close_source {
            self.close_browser_window(source_wid);
        } else if let Some(source_bw) = self.windows.get_mut(&source_wid) {
            source_bw
                .engine
                .refresh_after_tab_extracted(&source_bw.window);
        }
    }
}
