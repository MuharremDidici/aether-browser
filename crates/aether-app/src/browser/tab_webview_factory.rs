//! Tab WebView2 creation (`.with_visible(false)`, `with_additional_browser_args`),
//! refcounted private profile management, URL sanitization, and per-tab teardown.

use super::forgetful::{consume_partition_wipe, partition_profile_dir};
use super::{ipc_vault, BrowserEngine};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::layout::compute_single_bounds;
use aether_core::models::INTERNAL_PROTOCOL;
use serde_json::json;
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::window::Window;
use wry::dpi::{LogicalPosition as WryLogicalPosition, LogicalSize as WryLogicalSize};
use wry::{Rect, WebContext, WebViewBuilder, WebViewBuilderExtWindows};

impl BrowserEngine {
    pub(super) fn ensure_private_web_context(&mut self) -> &mut WebContext {
        let dir = self
            .private_profile_dir
            .get_or_insert_with(|| self.runtime.acquire_private_profile_dir())
            .clone();
        self.private_web_context.get_or_insert_with(|| {
            let _ = std::fs::create_dir_all(&dir);
            WebContext::new(Some(dir))
        })
    }

    pub(super) fn cleanup_tab_metadata_and_hooks(&mut self, tab_id: &str) {
        super::ipc_tabs::clear_pending_history_tab(tab_id);
        self.pending_suspend_tabs.remove(tab_id);
        self.password_form_tabs.remove(tab_id);
        self.tab_certificates.remove(tab_id);
        self.tab_media_states.remove(tab_id);
        self.pending_allowed_local_files.remove(tab_id);
        if self
            .pending_password_prompt
            .as_ref()
            .map(|p| p.tab_id.as_str())
            == Some(tab_id)
        {
            self.clear_pending_password_prompt();
        }
        let cancelled_ai: Vec<String> = self
            .pending_ai_jobs
            .iter()
            .filter(|(_, job)| job.tab_id == tab_id)
            .map(|(k, _)| k.clone())
            .collect();
        for token in cancelled_ai {
            if let Some(job) = self.pending_ai_jobs.remove(&token) {
                let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                    id: job.ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": false,
                        "message": "",
                        "error": "Tab closed or hibernated",
                    }),
                });
            }
        }
        self.tab_visual_state.remove(tab_id);
        self.pending_burn_navigations
            .retain(|_, (tid, _)| tid != tab_id);
        webview2_hooks::security_cert::clear_tab_cert_scope(tab_id);
        webview2_hooks::cleanup_tab_hooks(tab_id);
    }

    pub(super) fn remove_tab_webview(&mut self, tab_id: &str) {
        self.cleanup_tab_metadata_and_hooks(tab_id);
        let removed_wv = self.tab_webviews.remove(tab_id);
        if let Some(wv) = removed_wv {
            webview2_hooks::invalidate_webview_region_cache(&wv);
            let env_key = webview2_hooks::get_webview_env_key(&wv);
            webview2_hooks::close_webview(&wv);
            drop(wv);
            if let Some(key) = env_key {
                webview2_hooks::evict_extended_cache_for_env(key);
            }
        }
        self.sync_shared_background_tabs_flag();
    }

    pub(super) fn drain_all_tab_webviews(&mut self, extra_tab_ids: &[String]) {
        let mut drain_ids: Vec<String> = self.tab_webviews.keys().cloned().collect();
        for id in extra_tab_ids {
            if !drain_ids.contains(id) {
                drain_ids.push(id.clone());
            }
        }
        for id in &drain_ids {
            self.remove_tab_webview(id);
        }
        for (_, wv) in self.pending_burn_webviews.drain() {
            webview2_hooks::invalidate_webview_region_cache(&wv);
            let env_key = webview2_hooks::get_webview_env_key(&wv);
            webview2_hooks::close_webview(&wv);
            drop(wv);
            if let Some(key) = env_key {
                webview2_hooks::evict_extended_cache_for_env(key);
            }
        }
    }

    pub fn cleanup_private_profile_with_mode(&mut self, sync_remove: bool) {
        let all_ids: Vec<String> = self.tab_webviews.keys().cloned().collect();
        for id in all_ids {
            if let Some(wv) = self.tab_webviews.get(&id) {
                webview2_hooks::clear_server_certificate_error_actions(wv);
            }
            self.remove_tab_webview(&id);
        }
        for (_, wv) in self.pending_burn_webviews.drain() {
            webview2_hooks::invalidate_webview_region_cache(&wv);
            webview2_hooks::close_webview(&wv);
            drop(wv);
        }
        let _ = self.private_web_context.take();
        if let Some(dir) = self.private_profile_dir.take() {
            if sync_remove {
                self.runtime.release_private_profile_dir_sync(&dir);
            } else {
                self.runtime.release_private_profile_dir(&dir);
            }
        }
    }

    #[allow(dead_code)]
    pub fn cleanup_private_profile(&mut self) {
        self.cleanup_private_profile_with_mode(false);
    }

    pub(super) fn wipe_private_context_if_empty(&mut self) {
        self.wipe_private_context_if_empty_with_mode(false);
    }

    pub(super) fn wipe_private_context_if_empty_with_mode(&mut self, sync_remove: bool) {
        if self.tabs.iter().any(|t| t.is_private) {
            return;
        }
        let _ = self.private_web_context.take();
        if let Some(dir) = self.private_profile_dir.take() {
            if sync_remove {
                self.runtime.release_private_profile_dir_sync(&dir);
            } else {
                self.runtime.release_private_profile_dir(&dir);
            }
        }
        self.purge_private_downloads_if_empty();
        webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope("private");
    }

    pub(super) fn ensure_tab_webview(&mut self, tab_id: &str, url: &str, window: &Window) {
        self.ensure_tab_webview_inner(tab_id, url, window, false);
    }

    pub(super) fn ensure_tab_webview_deferred_for_oauth(
        &mut self,
        tab_id: &str,
        url: &str,
        window: &Window,
    ) {
        self.ensure_tab_webview_inner(tab_id, url, window, true);
    }

    fn ensure_tab_webview_inner(
        &mut self,
        tab_id: &str,
        url: &str,
        window: &Window,
        defer_nav_for_oauth: bool,
    ) {
        if url.starts_with(INTERNAL_PROTOCOL) || self.tab_webviews.contains_key(tab_id) {
            return;
        }

        let scale = window.scale_factor();
        let size: LogicalSize<i32> = window.inner_size().to_logical(scale);
        let rect = compute_single_bounds(size.width, size.height, self.insets);
        let tab_id_title = tab_id.to_string();
        let tab_id_load = tab_id.to_string();
        let proxy_title = self.proxy.clone();
        let proxy_load = self.proxy.clone();

        let (is_private, ws_id, initial_scroll_y, zoom_factor, is_muted) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| {
                (
                    t.is_private,
                    t.workspace_id.clone(),
                    t.scroll_y,
                    t.zoom_factor,
                    t.is_muted,
                )
            })
            .unwrap_or((false, self.active_workspace_id.clone(), None, 1.0, false));

        let partition = self.workspace_partition(&ws_id);
        let data_dir = self.storage_lock().data_dir().to_path_buf();
        let runtime = self.runtime.clone();
        let allowed_user_local_file = self.pending_allowed_local_files.remove(tab_id);

        let web_ctx: &mut WebContext = if is_private {
            self.ensure_private_web_context()
        } else {
            let is_new = !self.workspace_contexts.contains_key(&partition);
            let ctx = self
                .workspace_contexts
                .entry(partition.clone())
                .or_insert_with(|| {
                    let dir = partition_profile_dir(&data_dir, &partition);
                    let _ = std::fs::create_dir_all(&dir);
                    WebContext::new(Some(dir))
                });
            if is_new {
                self.runtime.mount_partition(&partition);
            }
            ctx
        };

        let target_url = url.trim().to_string();
        let shield_nav_gate = runtime.shield.clone();
        // Always start on about:blank so security/shield/permission/wipes/UA/zoom/throttle
        // hooks attach BEFORE any remote origin executes or loads subresources.
        let mut builder = WebViewBuilder::with_web_context(web_ctx)
            .with_visible(false)
            .with_url("about:blank")
            .with_bounds(Rect {
                position: WryLogicalPosition::new(rect.x, rect.y).into(),
                size: WryLogicalSize::new(rect.width.max(1), rect.height.max(1)).into(),
            })
            .with_document_title_changed_handler(move |title| {
                let _ = proxy_title.send_event(UserEvent::TabTitleChanged {
                    tab_id: tab_id_title.clone(),
                    title,
                });
            })
            .with_navigation_handler(move |nav_url| {
                if !aether_shield::is_safe_local_file_url(&nav_url)
                    && nav_url
                        .split(':')
                        .next()
                        .map(|s| s.eq_ignore_ascii_case("file"))
                        .unwrap_or(false)
                {
                    return false;
                }
                shield_nav_gate
                    .read()
                    .map(|sh| sh.is_url_allowed(&nav_url))
                    .unwrap_or(true)
            })
            .with_on_page_load_handler(move |event, _url| {
                let loading = matches!(event, wry::PageLoadEvent::Started);
                let _ = proxy_load.send_event(UserEvent::TabLoadingChanged {
                    tab_id: tab_id_load.clone(),
                    loading,
                });
            });

        if is_private {
            builder = builder.with_incognito(true);
        }
        let effective_tab_args =
            resolve_effective_tab_browser_args(&runtime.tab_args, runtime.external_webview2_args);
        if !effective_tab_args.is_empty() {
            builder = builder.with_additional_browser_args(&effective_tab_args);
        }
        let _ = LogicalPosition::<i32>::new(rect.x, rect.y);

        match builder.build_as_child(window) {
            Ok(wv) => {
                crate::window_subclass::subclass_tab_webview_child(&wv, window);
                let mut defer_nav_until_burn = false;
                if !is_private {
                    let local_wipe =
                        consume_partition_wipe(&mut self.pending_partition_wipes, &partition);
                    let shared_wipe = self.runtime.consume_partition_wipe(&partition);
                    let combined_wipe = match (local_wipe, shared_wipe) {
                        (Some(mut a), Some(b)) => {
                            a.merge(&b);
                            Some(a)
                        }
                        (Some(a), None) | (None, Some(a)) => Some(a),
                        (None, None) => None,
                    };
                    if let Some(wipe) = combined_wipe {
                        if wipe.full_burn {
                            webview2_hooks::clear_webview2_browsing_data(&wv);
                        } else {
                            webview2_hooks::clear_webview2_browsing_data_granular(
                                &wv,
                                wipe.cookies,
                                wipe.cache,
                                wipe.local_storage,
                                wipe.range_ms,
                            );
                        }
                    }
                    defer_nav_until_burn = self.flush_pending_forgetful_burns_for_partition(
                        &partition,
                        &wv,
                        tab_id,
                        &target_url,
                    );
                }
                let cert_scope =
                    webview2_hooks::security_cert::cert_scope_for_tab(is_private, &partition);
                webview2_hooks::security_cert::set_tab_cert_scope(tab_id, &cert_scope);
                let proxy_port = {
                    let p = runtime
                        .effective_proxy_port
                        .load(std::sync::atomic::Ordering::Relaxed);
                    if p > 0 {
                        p
                    } else {
                        self.effective_proxy_port
                    }
                };
                webview2_hooks::attach_tab_hooks(
                    &wv,
                    tab_id.to_string(),
                    window.id(),
                    ws_id.clone(),
                    is_private,
                    initial_scroll_y,
                    allowed_user_local_file,
                    runtime.shield.clone(),
                    runtime.boost_css_map.clone(),
                    runtime.download_settings.clone(),
                    runtime.block_heavy_media.clone(),
                    runtime.shortcut_map.clone(),
                    runtime.locale_strings.clone(),
                    runtime.proxy_auth_credentials(),
                    proxy_port,
                    self.proxy.clone(),
                );
                webview2_hooks::attach_permission_handler(
                    &wv,
                    runtime.permissions_map.clone(),
                    is_private,
                );

                let settings = self.storage_lock().settings();
                let tab_theme = self.effective_theme_for_workspace(&ws_id);
                webview2_hooks::set_preferred_color_scheme(&wv, &tab_theme);
                if is_muted {
                    webview2_hooks::set_webview_muted(&wv, true);
                }
                let (block_3p, strict_tp) = {
                    let guard = runtime.shield.read().ok();
                    guard
                        .map(|g| {
                            let c = g.config();
                            (
                                c.enabled && c.block_third_party_cookies,
                                c.enabled && c.strict_tracking_prevention,
                            )
                        })
                        .unwrap_or((true, false))
                };
                webview2_hooks::theme_eco::update_tracking_prevention_with_strict(
                    &wv, block_3p, strict_tp,
                );
                if settings.user_agent_preset != "default" {
                    webview2_hooks::apply_user_agent_preset(&wv, &settings.user_agent_preset);
                }
                let effective_zoom = ipc_vault::extract_origin_strict(&target_url)
                    .and_then(|o| runtime.get_origin_zoom(&o))
                    .unwrap_or(zoom_factor);
                if (effective_zoom - 1.0).abs() > 0.01 {
                    webview2_hooks::set_zoom_factor(&wv, effective_zoom);
                }
                let lim = settings.resource_limiter.clone().clamped();
                if lim.network_limit_enabled {
                    webview2_hooks::apply_network_throttle_cdp(
                        &wv,
                        true,
                        lim.network_download_kbps,
                        lim.network_upload_kbps,
                    );
                }
                self.tab_webviews.insert(tab_id.to_string(), wv);
                self.apply_eco_throttle_for_tab(tab_id);
                if !defer_nav_for_oauth
                    && !defer_nav_until_burn
                    && !target_url.is_empty()
                    && target_url != "about:blank"
                {
                    if let Some(mounted) = self.tab_webviews.get(tab_id) {
                        let _ = mounted.load_url(&target_url);
                    }
                }
            }
            Err(err) => {
                eprintln!("[aether] failed to build tab webview {tab_id} ({target_url}): {err}");
                let _ = self.proxy.send_event(UserEvent::TabNavigationError {
                    tab_id: tab_id.to_string(),
                    url: target_url,
                    kind: "webview-init".to_string(),
                    code: format!("{err}"),
                });
            }
        }
    }

    pub(super) fn sanitize_and_validate_url(&self, candidate: String) -> Option<String> {
        let (clean, stripped) =
            sanitize_and_validate_url_with_shield(&self.runtime.shield, candidate)?;
        if stripped > 0 {
            let _ = self.proxy.send_event(UserEvent::ShieldStatsChanged);
        }
        Some(clean)
    }
}

fn resolve_effective_tab_browser_args_with_env(
    tab_args: &str,
    external_webview2_args: bool,
    external_env_value: Option<&str>,
) -> String {
    if external_webview2_args {
        webview2_hooks::theme_eco::merge_mandatory_webview2_args(tab_args, external_env_value)
    } else {
        tab_args.to_string()
    }
}

fn resolve_effective_tab_browser_args(tab_args: &str, external_webview2_args: bool) -> String {
    if external_webview2_args {
        let ext = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
        resolve_effective_tab_browser_args_with_env(tab_args, true, ext.as_deref())
    } else {
        tab_args.to_string()
    }
}

pub(crate) fn sanitize_and_validate_url_with_shield(
    shield: &std::sync::Arc<crate::app_runtime::SharedShield>,
    candidate: String,
) -> Option<(String, usize)> {
    let trimmed = candidate.trim();
    if trimmed
        .as_bytes()
        .get(..12)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"view-source:"))
    {
        return aether_shield::is_valid_view_source_url(trimmed).then(|| (trimmed.to_string(), 0));
    }
    if candidate.starts_with(INTERNAL_PROTOCOL) || aether_shield::is_safe_local_file_url(&candidate)
    {
        return Some((candidate, 0));
    }
    if let Ok(mut sh) = shield.lock() {
        if !sh.is_url_allowed(&candidate) {
            return None;
        }
        let (clean, stripped) = sh.sanitize_url_with_count(&candidate);
        Some((clean, stripped))
    } else {
        Some((candidate, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        resolve_effective_tab_browser_args_with_env, sanitize_and_validate_url_with_shield,
    };
    use crate::app_runtime::SharedShield;
    use aether_core::models::ShieldConfig;
    use aether_shield::ShieldEngine;
    use std::sync::Arc;

    #[test]
    fn sanitize_and_validate_url_handles_multibyte_utf8_without_slice_panic() {
        let shield = Arc::new(SharedShield::new(ShieldEngine::new_empty(
            ShieldConfig::default(),
        )));

        let res = sanitize_and_validate_url_with_shield(&shield, "https://aöç.com".to_string());
        assert_eq!(
            res.as_ref().map(|(u, _)| u.as_str()),
            Some("https://xn--a-6fa8b.com/")
        );

        let vs = sanitize_and_validate_url_with_shield(
            &shield,
            "VIEW-SOURCE:https://aöç.com".to_string(),
        );
        assert_eq!(
            vs.as_ref().map(|(u, _)| u.as_str()),
            Some("VIEW-SOURCE:https://aöç.com")
        );

        assert!(sanitize_and_validate_url_with_shield(&shield, "https://ö".to_string()).is_some());
        assert!(sanitize_and_validate_url_with_shield(
            &shield,
            "VIEW-SOURCE:javascript:alert(1)".to_string()
        )
        .is_none());
        assert!(sanitize_and_validate_url_with_shield(
            &shield,
            "VIEW-SOURCE:file:///C:/ok.html".to_string()
        )
        .is_none());
        assert!(sanitize_and_validate_url_with_shield(
            &shield,
            "VIEW-SOURCE:https://example.com/ok.html".to_string()
        )
        .is_some());

        let js = sanitize_and_validate_url_with_shield(&shield, "javascript:alert(1)".to_string());
        assert!(js.is_none());
    }

    #[test]
    fn external_webview2_args_preserve_mandatory_aether_security_flags() {
        let aether_args = "--webrtc-ip-handling-policy=disable_non_proxied_udp --proxy-server=http://127.0.0.1:49152 --disable-quic";
        let resolved = resolve_effective_tab_browser_args_with_env(
            aether_args,
            true,
            Some("--enable-logging --disable-quic --proxy-server=http://10.0.0.1:8080"),
        );
        assert!(resolved.contains("--proxy-server=http://127.0.0.1:49152"));
        assert!(!resolved.contains("10.0.0.1:8080"));
        assert!(resolved.contains("--webrtc-ip-handling-policy=disable_non_proxied_udp"));
        assert_eq!(resolved.matches("--disable-quic").count(), 1);
        assert!(resolved.contains("--enable-logging"));
    }
}
