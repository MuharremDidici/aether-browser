//! Window creation, Chrome WebView2 crash recovery, primary promotion, and teardown.

use super::boot::{
    build_chrome_webview_for_window, schedule_window_reveal_fallback, ChromeWebViewBootConfig,
};
use super::{resolve_initial_window_theme, window_raw_hwnd, BrowserWindow, WindowManagerState};
use crate::browser::{self, BrowserEngine, DetachedLiveTab, DetachedWindowPayload};
use crate::compositor;
use crate::events::UserEvent;
use crate::instance_bootstrap;
use crate::webview2_hooks;
use crate::window_subclass;
use std::rc::Rc;
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{WindowBuilder, WindowId};

impl WindowManagerState {
    pub fn create_browser_window(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        is_secondary: bool,
        payload: Option<&DetachedWindowPayload>,
        detached_live: Option<DetachedLiveTab>,
    ) -> Option<WindowId> {
        self.create_browser_window_with_fallback(target, is_secondary, payload, detached_live)
            .ok()
    }

    pub fn create_browser_window_with_fallback(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        is_secondary: bool,
        payload: Option<&DetachedWindowPayload>,
        detached_live: Option<DetachedLiveTab>,
    ) -> Result<WindowId, Option<Box<DetachedLiveTab>>> {
        let is_private_window = payload.and_then(|p| p.is_private) == Some(true)
            || detached_live.as_ref().is_some_and(|l| l.tab.is_private);
        let initial_title = if is_private_window {
            "Aether Browser (Private)"
        } else {
            "Aether Browser"
        };
        let (
            mica_requested,
            initial_theme,
            theme_modifiers,
            global_launcher_enabled,
            global_launcher_override,
        ) = self
            .runtime
            .storage
            .lock()
            .map(|s| {
                let cfg = s.settings_ref();
                let theme = if is_private_window {
                    "dark".into()
                } else {
                    resolve_initial_window_theme(cfg, detached_live.as_ref())
                };
                (
                    cfg.mica_backdrop,
                    theme,
                    compositor::theme_modifiers_from_settings(cfg, is_private_window),
                    cfg.global_launcher_enabled,
                    cfg.shortcut_overrides.get("tools.globalLauncher").cloned(),
                )
            })
            .unwrap_or_else(|_| {
                let default_cfg = aether_core::models::BrowserSettings::default();
                (
                    default_cfg.mica_backdrop,
                    "dark".into(),
                    compositor::theme_modifiers_from_settings(&default_cfg, is_private_window),
                    true,
                    None,
                )
            });
        let mica_active =
            compositor::should_enable_mica_backdrop_for_modifiers(mica_requested, theme_modifiers);

        let mut wb = WindowBuilder::new()
            .with_title(initial_title)
            .with_decorations(false)
            .with_visible(false)
            .with_transparent(mica_active)
            .with_inner_size(LogicalSize::new(1320.0, 840.0))
            .with_min_inner_size(LogicalSize::new(520.0, 420.0));
        if let Some(icon) = instance_bootstrap::load_window_icon() {
            wb = wb.with_window_icon(Some(icon));
        }
        let window = match wb.build(target) {
            Ok(w) => w,
            Err(e) => {
                if !is_secondary {
                    instance_bootstrap::show_fatal_error(
                        "Aether Browser Startup Error",
                        &format!("Failed to create main window: {e}"),
                    );
                }
                return Err(detached_live.map(Box::new));
            }
        };

        if let Some(p) = payload {
            let scale = window.scale_factor();
            let logical_w = p.width.map(|w| {
                if p.size_is_logical {
                    w as f64
                } else {
                    w as f64 / scale
                }
            });
            let logical_h = p.height.map(|h| {
                if p.size_is_logical {
                    h as f64
                } else {
                    h as f64 / scale
                }
            });
            if let (Some(sx), Some(sy)) = (p.screen_x, p.screen_y) {
                browser::position_window_at_point(&window, sx, sy, logical_w, logical_h);
            } else {
                if let (Some(w), Some(h)) = (logical_w, logical_h) {
                    window.set_inner_size(LogicalSize::new(w.max(400.0), h.max(300.0)));
                }
                browser::clamp_window_to_monitor(&window);
            }
        } else {
            browser::clamp_window_to_monitor(&window);
        }

        let (mica_active, bg_colorref) = compositor::apply_hwnd_mica_pre_webview_with_modifiers(
            &window,
            &initial_theme,
            theme_modifiers,
            mica_requested,
        );
        window_subclass::install_frameless_subclasses(&window);
        window_subclass::sync_global_launcher_hotkey(
            &window,
            global_launcher_enabled,
            global_launcher_override.as_deref(),
        );
        // Keep the initial HWND hidden until Chrome WebView2 boots and fires `chrome:ready`
        // (backed by the 150ms `schedule_window_reveal_fallback` safety timer) so users never
        // see a blank solid GDI window flash before first Chrome paint.
        let initially_visible = window.is_visible();

        let window_id = window.id();
        let chrome_wv = match build_chrome_webview_for_window(
            &window,
            window_id,
            &self.runtime,
            self.proxy.clone(),
            ChromeWebViewBootConfig {
                mica_active,
                initial_theme: &initial_theme,
                bg_colorref,
                is_private: is_private_window,
            },
        ) {
            Ok(wv) => Rc::new(wv),
            Err(err) => {
                if !is_secondary {
                    instance_bootstrap::show_fatal_error("Aether Browser Startup Error", &err);
                }
                return Err(detached_live.map(Box::new));
            }
        };
        window_subclass::subclass_tab_webview_child(&chrome_wv, &window);
        webview2_hooks::send_webview_to_bottom(&chrome_wv);

        let mut engine = BrowserEngine::new_with_runtime(
            self.runtime.clone(),
            self.proxy.clone(),
            is_secondary,
            Some(window_id),
        );
        engine.set_chrome_webview(Rc::clone(&chrome_wv));
        engine.refresh_chrome_process_pids(&chrome_wv);

        if let Some(live) = detached_live {
            engine.adopt_detached_live_tab(live, &window);
        } else if let Some(p) = payload {
            engine.init_detached_window_tab(p, &window);
        }
        if initially_visible {
            engine.on_window_focused();
        }

        let phys = window.inner_size();
        self.window_z_order.push(window_id);
        self.focused_window_id = Some(window_id);
        self.windows.insert(
            window_id,
            BrowserWindow {
                window,
                chrome_webview: chrome_wv,
                engine,
                last_chrome_phys: (phys.width, phys.height),
                was_minimized: false,
                initial_shown: initially_visible,
            },
        );
        if !initially_visible {
            schedule_window_reveal_fallback(self.proxy.clone(), window_id);
        }

        Ok(window_id)
    }

    pub fn rebuild_chrome_webview_on_crash(&mut self, window_id: WindowId) {
        let Some(bw) = self.windows.get_mut(&window_id) else {
            return;
        };
        let is_private_window = bw.engine.is_private_window_context();
        let (mica_requested, initial_theme, theme_modifiers) = self
            .runtime
            .storage
            .lock()
            .map(|s| {
                let cfg = s.settings_ref();
                let theme = if is_private_window {
                    "dark".to_string()
                } else {
                    aether_core::models::effective_global_theme(cfg)
                };
                (
                    cfg.mica_backdrop,
                    theme,
                    compositor::theme_modifiers_from_settings(cfg, is_private_window),
                )
            })
            .unwrap_or_else(|_| {
                let default_cfg = aether_core::models::BrowserSettings::default();
                (
                    default_cfg.mica_backdrop,
                    "dark".to_string(),
                    compositor::theme_modifiers_from_settings(&default_cfg, is_private_window),
                )
            });
        let (mica_active, bg_colorref) = compositor::apply_hwnd_mica_pre_webview_with_modifiers(
            &bw.window,
            &initial_theme,
            theme_modifiers,
            mica_requested,
        );

        bw.chrome_webview.close();
        if self.runtime.has_tab_env_manager() {
            let env_mgr = self
                .runtime
                .get_or_init_tab_env_manager(window_raw_hwnd(&bw.window), None);
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            let _ = mgr.invalidate_chrome_env_if_exited();
        }

        let mut rebuilt = build_chrome_webview_for_window(
            &bw.window,
            window_id,
            &self.runtime,
            self.proxy.clone(),
            ChromeWebViewBootConfig {
                mica_active,
                initial_theme: &initial_theme,
                bg_colorref,
                is_private: is_private_window,
            },
        );
        if rebuilt.is_err() && self.runtime.has_tab_env_manager() {
            // BrowserProcessExited (kind == 0) may have killed the isolated chrome_env before its
            // async exit notification arrived; invalidate chrome_env without disturbing direct_env
            // web tabs and retry once cleanly.
            let env_mgr = self
                .runtime
                .get_or_init_tab_env_manager(window_raw_hwnd(&bw.window), None);
            {
                let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                mgr.invalidate_chrome_env();
            }
            rebuilt = build_chrome_webview_for_window(
                &bw.window,
                window_id,
                &self.runtime,
                self.proxy.clone(),
                ChromeWebViewBootConfig {
                    mica_active,
                    initial_theme: &initial_theme,
                    bg_colorref,
                    is_private: is_private_window,
                },
            );
        }

        match rebuilt {
            Ok(new_wv) => {
                let rc = Rc::new(new_wv);
                let _ = compositor::apply_window_mica_policy_with_modifiers(
                    &bw.window,
                    &*rc,
                    &initial_theme,
                    theme_modifiers,
                    mica_requested,
                );
                window_subclass::subclass_tab_webview_child(&rc, &bw.window);
                webview2_hooks::send_webview_to_bottom(&rc);
                bw.chrome_webview = Rc::clone(&rc);
                bw.engine.set_chrome_webview(Rc::clone(&rc));
                bw.engine.reset_tabs_broadcast_cache();
                bw.engine.refresh_chrome_process_pids(&*rc);
                bw.engine.layout_webviews(&bw.window);
            }
            Err(err) => {
                eprintln!(
                    "[aether] failed to rebuild crashed chrome webview ({err}); closing window"
                );
                self.close_browser_window(window_id);
                if self.windows.is_empty() {
                    self.exit_armed = true;
                }
            }
        }
    }

    pub fn promote_primary_if_needed(&mut self, closing_wid: WindowId) {
        let was_primary = self
            .windows
            .get(&closing_wid)
            .map(|bw| !bw.engine.is_secondary_window)
            .unwrap_or(false);
        if !was_primary {
            return;
        }
        let closing_tabs = self
            .windows
            .get(&closing_wid)
            .map(|bw| bw.engine.tabs.clone())
            .unwrap_or_default();

        // Pick surviving window with the most tabs so a 1-tab detached window isn't preferred over a full one.
        let promote_id = self
            .windows
            .iter()
            .filter(|(&wid, _)| wid != closing_wid)
            .max_by_key(|(_, bw)| bw.engine.tabs.len())
            .map(|(&wid, _)| wid);

        let Some(target_wid) = promote_id else {
            return;
        };
        if let Some(closing_bw) = self.windows.get_mut(&closing_wid) {
            // Demote closing primary so subsequent window-only teardown cannot overwrite session.json.
            closing_bw.engine.is_secondary_window = true;
        }
        if let Some(bw) = self.windows.get_mut(&target_wid) {
            bw.engine.is_secondary_window = false;
            bw.engine.merge_closed_tabs_from(&closing_tabs);
        }
        let survivor_refs: Vec<&BrowserEngine> = self
            .windows
            .iter()
            .filter(|(&wid, _)| wid != closing_wid)
            .map(|(_, bw)| &bw.engine)
            .collect();
        if let Some(promoted) = self.windows.get(&target_wid) {
            promoted
                .engine
                .save_multi_window_session_from(&survivor_refs);
        }
    }

    pub fn close_browser_window(&mut self, window_id: WindowId) {
        self.close_browser_window_inner(window_id, false);
    }

    pub fn quit_all_windows(&mut self) {
        if !self.windows.is_empty() {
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
        }
        let wids: Vec<WindowId> = self.windows.keys().copied().collect();
        for wid in wids {
            self.close_browser_window_inner(wid, true);
        }
    }

    fn close_browser_window_inner(&mut self, window_id: WindowId, is_app_quit: bool) {
        if !self.closing_windows.insert(window_id) {
            return;
        }
        if !is_app_quit {
            self.promote_primary_if_needed(window_id);
        }
        let Some(mut bw) = self.windows.remove(&window_id) else {
            self.closing_windows.remove(&window_id);
            return;
        };
        self.ipc_owners.retain(|_, (wid, _, _)| *wid != window_id);
        self.window_z_order.retain(|&id| id != window_id);
        if self.active_drop_preview_window == Some(window_id) {
            self.active_drop_preview_window = None;
        }
        if self
            .active_single_tab_drag
            .as_ref()
            .is_some_and(|d| d.window_id == window_id)
        {
            self.clear_single_tab_drag();
        }
        if self.focused_window_id == Some(window_id) {
            self.focused_window_id = self
                .window_z_order
                .last()
                .copied()
                .or_else(|| self.windows.keys().next().copied());
        }
        let is_last_window = self.windows.is_empty();
        if is_last_window {
            bw.engine.cancel_all_work_expeditions();
            bw.engine.stop_all_scheduled_tasks();
            crate::voice_local::shutdown_voice_on_pure();
            bw.engine.clear_in_memory_rag_on_pure();
        } else {
            bw.engine.cancel_all_work_expeditions();
        }
        #[cfg(target_os = "windows")]
        let chrome_browser_pid = if is_last_window {
            use crate::webview2_hooks::AsWebViewRef;
            bw.chrome_webview
                .wv_core()
                .and_then(|core| {
                    let mut pid = 0u32;
                    // SAFETY: `core` is a live COM `ICoreWebView2` interface pointer on the UI
                    // thread and `&mut pid` is a valid stack `u32` out-parameter.
                    unsafe { core.BrowserProcessId(&mut pid).ok().map(|_| pid) }
                })
                .unwrap_or(0)
        } else {
            0
        };
        if is_last_window {
            self.exit_armed = true;
            self.runtime.shutdown_mcp_bridge();
            // Hide the closing window immediately so close feels instant while WebView2
            // finishes flushing cookies and SQLite WALs in the background (~300ms).
            bw.window.set_visible(false);
            webview2_hooks::cancel_all_downloads();
            // Release chrome_webview's controller before shutdown_cleanly() so
            // live_direct_controllers drops to 0 and shutdown_all_and_wait waits for flush/exit.
            bw.chrome_webview.close();
            if is_app_quit {
                bw.engine.shutdown_cleanly_for_quit();
            } else {
                bw.engine.shutdown_cleanly();
            }
        } else {
            let any_other_private = self.windows.values().any(|w| w.engine.has_private_tabs());
            if is_app_quit {
                bw.engine.shutdown_window_only_for_quit(any_other_private);
            } else {
                // Surviving windows already hold primary status after `promote_primary_if_needed`.
                bw.engine.is_secondary_window = true;
                bw.engine.shutdown_window_only(any_other_private);
            }
        }
        window_subclass::clear_window_subclass_state(&bw.window);
        webview2_hooks::invalidate_webview_region_cache(&bw.chrome_webview);
        let _ = self
            .runtime
            .telemetry_tx
            .send(browser::TelemetryJob::RemoveWindow(window_id));
        drop(bw);
        if is_app_quit || is_last_window {
            window_subclass::unregister_global_launcher_hotkey();
        } else {
            let (launcher_enabled, launcher_override) = self
                .runtime
                .storage
                .lock()
                .map(|s| {
                    let cfg = s.settings_ref();
                    (
                        cfg.global_launcher_enabled,
                        cfg.shortcut_overrides.get("tools.globalLauncher").cloned(),
                    )
                })
                .unwrap_or((false, None));
            if launcher_enabled {
                if let Some(remaining) = self.windows.values().next() {
                    window_subclass::sync_global_launcher_hotkey(
                        &remaining.window,
                        true,
                        launcher_override.as_deref(),
                    );
                }
            }
        }
        #[cfg(target_os = "windows")]
        if is_last_window && chrome_browser_pid != 0 {
            let _ = webview2_hooks::env_manager::wait_for_browser_pid_exit(
                chrome_browser_pid,
                std::time::Duration::from_millis(1000),
            );
        }
    }
}
