use super::super::resource_filter;
use super::super::security_cert::{
    map_web_error_status_code, should_suppress_error_page_for_http_response,
};
use super::policy::{
    is_allowed_local_file_uri, is_blocked_subframe_scheme, is_chrome_scheme_uri,
    is_file_scheme_uri, is_trusted_oauth_popup_url, should_ignore_superseded_nav_failure,
    should_passthrough_external_navigation, wrap_site_delta_script, LocalProxyAuthRetryState,
    SiteDeltaTracker, LOCAL_PROXY_AUTH_FALLBACK_TIMEOUT, WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
};
use super::state::LocalFileSlot;
use crate::app_runtime::SharedShield;
use crate::events::UserEvent;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tao::event_loop::EventLoopProxy;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2NavigationCompletedEventArgs,
    ICoreWebView2NavigationCompletedEventArgs2, ICoreWebView2NavigationStartingEventArgs,
    COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN,
};
use webview2_com::{
    take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
};
use windows::core::{Interface, HSTRING, PWSTR};

#[derive(Default)]
pub(super) struct NavScriptState {
    generation: u64,
    script_id: Option<String>,
}

enum NavOutcome {
    Disallow,
    Threat { kind: String, rule: Option<String> },
    Redirect(String),
    Allow { is_http: bool, site_js: String },
}

pub(super) struct NavigationStartingCtx {
    pub(super) tab_id: String,
    pub(super) shield: Arc<SharedShield>,
    pub(super) proxy: EventLoopProxy<UserEvent>,
    pub(super) current_top_url: Arc<Mutex<String>>,
    pub(super) pending_nav: Arc<Mutex<(u64, String)>>,
    pub(super) pending_main_nav: Arc<Mutex<resource_filter::PendingMainFrameNav>>,
    pub(super) main_nav_active: Arc<AtomicBool>,
    pub(super) https_loop_guard: Arc<Mutex<resource_filter::HttpsUpgradeLoopGuard>>,
    pub(super) local_file_slot: LocalFileSlot,
    pub(super) site_delta_tracker: Arc<Mutex<SiteDeltaTracker>>,
    pub(super) nav_script_state: Arc<Mutex<NavScriptState>>,
    pub(super) local_proxy_auth_retry: Arc<Mutex<LocalProxyAuthRetryState>>,
    pub(super) fallback_gen: Arc<AtomicU64>,
}

pub(super) struct NavigationCompletedCtx {
    pub(super) tab_id: String,
    pub(super) initial_scroll_y: Option<u32>,
    pub(super) proxy: EventLoopProxy<UserEvent>,
    pub(super) current_top_url: Arc<Mutex<String>>,
    pub(super) pending_nav: Arc<Mutex<(u64, String)>>,
    pub(super) pending_main_nav: Arc<Mutex<resource_filter::PendingMainFrameNav>>,
    pub(super) main_nav_active: Arc<AtomicBool>,
    pub(super) local_proxy_auth_retry: Arc<Mutex<LocalProxyAuthRetryState>>,
    pub(super) fallback_gen: Arc<AtomicU64>,
}

pub(super) fn should_cancel_external_navigation_without_interceptor(
    uri: &str,
    interceptor_active: bool,
) -> bool {
    should_passthrough_external_navigation(uri) && !interceptor_active
}

pub(super) fn is_http_or_https_uri(uri: &str) -> bool {
    uri.get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || uri
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

fn evaluate_navigation_outcome(
    uri: &str,
    shield: &SharedShield,
    local_file_slot: &LocalFileSlot,
    https_guard: &Mutex<resource_filter::HttpsUpgradeLoopGuard>,
) -> NavOutcome {
    // Allow ONLY user-initiated safe local file:// URL (and #fragment / reloads on that same file);
    // explicitly disallow any other file: URI rather than falling through to is_url_allowed.
    if is_file_scheme_uri(uri) {
        let allowed_local = local_file_slot
            .lock()
            .ok()
            .map(|g| is_allowed_local_file_uri(uri, g.as_deref()))
            .unwrap_or(false);
        return if allowed_local {
            NavOutcome::Allow {
                is_http: false,
                site_js: String::new(),
            }
        } else {
            NavOutcome::Disallow
        };
    }

    let is_http = is_http_or_https_uri(uri);
    let is_oauth = is_http && is_trusted_oauth_popup_url(uri);

    shield
        .lock()
        .map(|mut g| {
            if !g.is_url_allowed(uri) {
                return NavOutcome::Disallow;
            }
            if !is_http {
                return NavOutcome::Allow {
                    is_http: false,
                    site_js: String::new(),
                };
            }
            if let Some(t) = g.check_main_frame_threat(uri) {
                return NavOutcome::Threat {
                    kind: t.kind,
                    rule: t.rule,
                };
            }
            if !is_oauth && g.config().enabled {
                let (clean, stripped) = g.sanitize_url_with_count(uri);
                let upgraded_https = uri
                    .get(..7)
                    .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
                    && clean
                        .get(..8)
                        .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
                let allow_upgrade = if upgraded_https {
                    https_guard
                        .lock()
                        .map(|mut hg| hg.allow_upgrade_at(uri, Instant::now()))
                        .unwrap_or(true)
                } else {
                    true
                };
                if allow_upgrade
                    && (stripped > 0 || upgraded_https)
                    && clean != uri
                    && clean != "about:blank"
                {
                    return NavOutcome::Redirect(clean);
                }
            }
            let site_js = g.site_cosmetic_delta_script(uri);
            NavOutcome::Allow {
                is_http: true,
                site_js,
            }
        })
        .unwrap_or(NavOutcome::Disallow)
}

/// Replaces the previously registered per-navigation cosmetic delta script for `sender`.
///
/// # Safety
/// Must be called on the UI STA thread owning `sender` while `sender` is a valid `ICoreWebView2`.
unsafe fn register_nav_site_delta_script(
    sender: &ICoreWebView2,
    uri: &str,
    site_js: &str,
    nav_script_state: &Arc<Mutex<NavScriptState>>,
) {
    let (my_gen, old_id) = nav_script_state
        .lock()
        .map(|mut st| {
            st.generation = st.generation.wrapping_add(1);
            (st.generation, st.script_id.take())
        })
        .unwrap_or((0, None));
    if let Some(old) = old_id {
        let _ = sender.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old));
    }
    let wrapped_js = wrap_site_delta_script(uri, site_js);
    if wrapped_js.is_empty() {
        return;
    }
    let h = HSTRING::from(wrapped_js);
    let st_cb = nav_script_state.clone();
    let sender_cb = sender.clone();
    let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
        move |_hr, id_str| {
            if !id_str.is_empty() {
                let stale = st_cb
                    .lock()
                    .map(|mut st| {
                        if st.generation == my_gen {
                            st.script_id = Some(id_str.clone());
                            false
                        } else {
                            true
                        }
                    })
                    .unwrap_or(true);
                if stale {
                    let _ =
                        sender_cb.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id_str));
                }
            }
            Ok(())
        },
    ));
    let _ = sender.AddScriptToExecuteOnDocumentCreated(&h, &done);
}

/// Applies a `NavOutcome` decision to WebView2 `NavigationStarting` args and shared tab state.
///
/// # Safety
/// Must be called on the UI STA thread owning `sender` and `args`.
unsafe fn apply_nav_outcome(
    sender: &ICoreWebView2,
    args: &ICoreWebView2NavigationStartingEventArgs,
    uri: String,
    is_user_initiated: bool,
    outcome: NavOutcome,
    ctx: &NavigationStartingCtx,
) {
    match outcome {
        NavOutcome::Disallow => {
            let _ = args.SetCancel(true);
            if let Ok(mut pending_main) = ctx.pending_main_nav.lock() {
                pending_main.clear();
            }
            ctx.main_nav_active.store(false, Ordering::Release);
        }
        NavOutcome::Threat { kind, rule } => {
            let _ = args.SetCancel(true);
            if let Ok(mut pending_main) = ctx.pending_main_nav.lock() {
                pending_main.clear();
            }
            ctx.main_nav_active.store(false, Ordering::Release);
            let _ = ctx.proxy.send_event(UserEvent::ShieldBlockedRequest {
                tab_id: ctx.tab_id.clone(),
                url: uri.clone(),
                resource_type: "document".to_string(),
                category: kind,
                rule_matched: rule.unwrap_or_else(|| "aether:safe-browsing".to_string()),
                timestamp: aether_core::models::now_millis(),
            });
            resource_filter::emit_shield_stats_changed_coalesced(&ctx.proxy);
            let _ = ctx.proxy.send_event(UserEvent::TabNavigationError {
                tab_id: ctx.tab_id.clone(),
                url: uri,
                kind: "blocked".to_string(),
                code: "SAFE_BROWSING".to_string(),
            });
        }
        NavOutcome::Redirect(clean_url) => {
            let _ = args.SetCancel(true);
            if let Ok(mut pending_main) = ctx.pending_main_nav.lock() {
                pending_main.start_navigation(&clean_url, true, Instant::now());
            }
            ctx.main_nav_active.store(true, Ordering::Release);
            let _ = sender.Navigate(&HSTRING::from(clean_url));
            resource_filter::emit_shield_stats_changed_coalesced(&ctx.proxy);
        }
        NavOutcome::Allow { is_http, site_js } => {
            if !is_file_scheme_uri(&uri) {
                if let Ok(mut g) = ctx.local_file_slot.lock() {
                    *g = None;
                }
            }
            if is_http {
                if let Ok(mut top) = ctx.current_top_url.lock() {
                    *top = uri.clone();
                }
                let shield_gen = resource_filter::current_shield_cosmetic_generation();
                if let Ok(mut tracker) = ctx.site_delta_tracker.lock() {
                    tracker.begin_navigation(&uri, shield_gen);
                }
                register_nav_site_delta_script(sender, &uri, &site_js, &ctx.nav_script_state);
                let is_whitelisted = ctx
                    .shield
                    .read()
                    .ok()
                    .is_some_and(|s| s.is_whitelisted(&uri));
                if !is_whitelisted {
                    super::state::record_bounce_navigation(
                        &ctx.tab_id,
                        &uri,
                        aether_core::models::now_millis(),
                        is_user_initiated,
                    );
                }
            }
            let _ = ctx.proxy.send_event(UserEvent::TabNavigated {
                tab_id: ctx.tab_id.clone(),
                url: uri,
            });
        }
    }
}

/// Attaches the `NavigationStarting` security gate, URL sanitizer, and site delta registrar.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid `ICoreWebView2`.
pub(super) unsafe fn attach_navigation_starting_handler(
    core: &ICoreWebView2,
    ctx: NavigationStartingCtx,
) {
    let nav_handler = NavigationStartingEventHandler::create(Box::new(move |sender, args| {
        let (Some(sender), Some(args)) = (sender, args) else {
            return Ok(());
        };
        let mut uri_raw = PWSTR::null();
        if args.Uri(&mut uri_raw).is_err() {
            return Ok(());
        }
        let uri = take_pwstr(uri_raw);
        if is_chrome_scheme_uri(&uri) {
            let _ = args.SetCancel(true);
            return Ok(());
        }
        if uri.is_empty() || uri.eq_ignore_ascii_case("about:blank") {
            return Ok(());
        }
        let mut nav_id = 0u64;
        let _ = args.NavigationId(&mut nav_id);
        if let Ok(mut pending) = ctx.pending_nav.lock() {
            *pending = (nav_id, uri.clone());
        }
        if should_passthrough_external_navigation(&uri) {
            let interceptor_active =
                super::super::permissions::is_external_uri_interceptor_active(&ctx.tab_id);
            if should_cancel_external_navigation_without_interceptor(&uri, interceptor_active) {
                let _ = args.SetCancel(true);
            }
            return Ok(());
        }

        let mut is_redirected = windows::core::BOOL(0);
        let _ = args.IsRedirected(&mut is_redirected);
        let mut is_user_initiated = windows::core::BOOL(0);
        let _ = args.IsUserInitiated(&mut is_user_initiated);
        ctx.fallback_gen.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut retry_state) = ctx.local_proxy_auth_retry.lock() {
            retry_state.note_main_frame_nav_starting(nav_id, is_user_initiated.as_bool());
        }
        if let Ok(mut pending_main) = ctx.pending_main_nav.lock() {
            pending_main.start_navigation(&uri, is_redirected.as_bool(), Instant::now());
        }
        ctx.main_nav_active.store(true, Ordering::Release);

        let outcome = evaluate_navigation_outcome(
            &uri,
            &ctx.shield,
            &ctx.local_file_slot,
            &ctx.https_loop_guard,
        );
        apply_nav_outcome(
            &sender,
            &args,
            uri,
            is_user_initiated.as_bool(),
            outcome,
            &ctx,
        );
        Ok(())
    }));
    let mut token = 0i64;
    if let Err(err) = core.add_NavigationStarting(&nav_handler, &mut token) {
        eprintln!("[aether-webview2] add_NavigationStarting failed: {err}");
    }
}

/// Attaches the `FrameNavigationStarting` security gate enforcing scheme allowlists and
/// Safe Browsing / homograph threat checks inside subframes.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid `ICoreWebView2`.
pub(super) unsafe fn attach_frame_navigation_starting_handler(
    core: &ICoreWebView2,
    tab_id: String,
    shield: Arc<SharedShield>,
    proxy: EventLoopProxy<UserEvent>,
) {
    let frame_handler = NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut uri_raw = PWSTR::null();
        if args.Uri(&mut uri_raw).is_err() {
            return Ok(());
        }
        let uri = take_pwstr(uri_raw);
        let trimmed = uri.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("about:blank")
            || trimmed.eq_ignore_ascii_case("about:srcdoc")
        {
            return Ok(());
        }
        if is_blocked_subframe_scheme(trimmed) {
            let _ = args.SetCancel(true);
            return Ok(());
        }
        let decision = shield
            .lock()
            .map(|g| {
                if !g.is_url_allowed(trimmed) {
                    return Err(("blocked".to_string(), None));
                }
                if is_http_or_https_uri(trimmed) {
                    if let Some(threat) = g.check_main_frame_threat(trimmed) {
                        return Err((threat.kind, threat.rule));
                    }
                }
                Ok(())
            })
            .unwrap_or_else(|_| Err(("blocked".to_string(), None)));
        if let Err((kind, rule)) = decision {
            let _ = args.SetCancel(true);
            let _ = proxy.send_event(UserEvent::ShieldBlockedRequest {
                tab_id: tab_id.clone(),
                url: uri,
                resource_type: "sub_frame".to_string(),
                category: kind,
                rule_matched: rule.unwrap_or_else(|| "aether:subframe-gate".to_string()),
                timestamp: aether_core::models::now_millis(),
            });
            resource_filter::emit_shield_stats_changed_coalesced(&proxy);
        }
        Ok(())
    }));
    let mut token = 0i64;
    if let Err(err) = core.add_FrameNavigationStarting(&frame_handler, &mut token) {
        eprintln!("[aether-webview2] add_FrameNavigationStarting failed: {err}");
    }
}

fn is_emittable_failed_url(failed_url: &str) -> bool {
    !failed_url.is_empty()
        && !failed_url.eq_ignore_ascii_case("about:blank")
        && !failed_url.starts_with(aether_core::models::INTERNAL_PROTOCOL)
        && !should_passthrough_external_navigation(failed_url)
}

fn schedule_proxy_auth_fallback_timer(ctx: &NavigationCompletedCtx, expected_gen: u64) {
    let fallback_gen = Arc::clone(&ctx.fallback_gen);
    let pending_nav = Arc::clone(&ctx.pending_nav);
    let pending_main_nav = Arc::clone(&ctx.pending_main_nav);
    let main_nav_active = Arc::clone(&ctx.main_nav_active);
    let local_proxy_auth_retry = Arc::clone(&ctx.local_proxy_auth_retry);
    let current_top_url = Arc::clone(&ctx.current_top_url);
    let proxy = ctx.proxy.clone();
    let tab_id = ctx.tab_id.clone();

    if let Err(err) = crate::browser::bg_pool::shared_timer_scheduler().schedule_after(
        LOCAL_PROXY_AUTH_FALLBACK_TIMEOUT,
        move || {
            if fallback_gen
                .compare_exchange(
                    expected_gen,
                    expected_gen.wrapping_add(1),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_err()
            {
                return;
            }
            let pending_url = pending_nav
                .lock()
                .ok()
                .map(|mut g| std::mem::take(&mut g.1))
                .unwrap_or_default();
            if let Ok(mut pending_main) = pending_main_nav.lock() {
                pending_main.clear();
            }
            main_nav_active.store(false, Ordering::Release);
            if let Ok(mut st) = local_proxy_auth_retry.lock() {
                st.note_navigation_finished();
            }
            let failed_url = if !pending_url.is_empty() {
                pending_url
            } else {
                current_top_url
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default()
            };
            if is_emittable_failed_url(&failed_url) {
                let (kind, code) = map_web_error_status_code(WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED)
                    .unwrap_or(("generic", "ERR_PROXY_AUTH_REQUIRED"));
                let _ = proxy.send_event(UserEvent::TabNavigationError {
                    tab_id,
                    url: failed_url,
                    kind: kind.to_string(),
                    code: code.to_string(),
                });
            }
        },
    ) {
        eprintln!("[aether-webview2] failed to schedule aether-407-fallback timer: {err}");
    }
}

/// Handles a failed `NavigationCompleted` event by emitting `TabNavigationError` when eligible.
///
/// # Safety
/// Must be called on the UI STA thread owning `sender` and `args`.
unsafe fn handle_navigation_completed_failure(
    sender: &ICoreWebView2,
    args: &ICoreWebView2NavigationCompletedEventArgs,
    status_raw: i32,
    pending_url: String,
    ctx: &NavigationCompletedCtx,
) {
    let mut http_status: i32 = 0;
    if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
        let _ = args2.HttpStatusCode(&mut http_status);
    }
    if should_suppress_error_page_for_http_response(status_raw, http_status) {
        return;
    }
    let Some((kind, code)) = map_web_error_status_code(status_raw) else {
        return;
    };
    let mut src_raw = PWSTR::null();
    let src_url = if sender.Source(&mut src_raw).is_ok() {
        take_pwstr(src_raw)
    } else {
        String::new()
    };
    let failed_url = if !pending_url.is_empty() {
        pending_url
    } else if !src_url.is_empty()
        && !src_url.eq_ignore_ascii_case("about:blank")
        && !src_url.starts_with("data:")
    {
        src_url
    } else {
        ctx.current_top_url
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    };
    if !is_emittable_failed_url(&failed_url) {
        return;
    }
    let _ = ctx.proxy.send_event(UserEvent::TabNavigationError {
        tab_id: ctx.tab_id.clone(),
        url: failed_url,
        kind: kind.to_string(),
        code: code.to_string(),
    });
}

/// Attaches the `NavigationCompleted` handler for scroll restoration and error reporting.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid `ICoreWebView2`.
pub(super) unsafe fn attach_navigation_completed_handler(
    core: &ICoreWebView2,
    ctx: NavigationCompletedCtx,
) {
    let pending_scroll = Arc::new(Mutex::new(ctx.initial_scroll_y.filter(|&y| y > 0)));
    let nav_completed_handler = NavigationCompletedEventHandler::create(Box::new(
        move |sender, args| {
            let (Some(sender), Some(args)) = (sender, args) else {
                return Ok(());
            };
            let mut completed_nav_id = 0u64;
            let _ = args.NavigationId(&mut completed_nav_id);
            let mut is_success = windows::core::BOOL(0);
            let _ = args.IsSuccess(&mut is_success);
            let is_superseded = ctx
                .pending_nav
                .lock()
                .ok()
                .is_some_and(|g| should_ignore_superseded_nav_failure(completed_nav_id, g.0));
            if is_superseded && !is_success.as_bool() {
                // A newer navigation (such as WebView2's automatic 407 proxy-auth retry or a
                // redirect) has already started; do not abort the active load or wipe pending state.
                return Ok(());
            }
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
            if !is_success.as_bool() {
                let _ = args.WebErrorStatus(&mut status);
                if ctx
                    .local_proxy_auth_retry
                    .lock()
                    .ok()
                    .is_some_and(|mut st| {
                        st.should_suppress_nav_failure_for_nav(status.0, completed_nav_id)
                    })
                {
                    // Edge WebView2 can emit VALID_PROXY_AUTHENTICATION_REQUIRED (18) right after
                    // BasicAuthenticationRequested answers a 407 challenge, before its automatic
                    // authenticated retry finishes; keep pending state alive briefly with a bounded
                    // fallback timer so the tab never hangs if no follow-up event arrives.
                    let expected_gen = ctx.fallback_gen.load(Ordering::Acquire);
                    schedule_proxy_auth_fallback_timer(&ctx, expected_gen);
                    return Ok(());
                }
            }
            ctx.fallback_gen.fetch_add(1, Ordering::AcqRel);
            let pending_url = ctx
                .pending_nav
                .lock()
                .ok()
                .map(|mut g| {
                    if !is_superseded && g.0 == completed_nav_id && !g.1.is_empty() {
                        std::mem::take(&mut g.1)
                    } else {
                        String::new()
                    }
                })
                .unwrap_or_default();
            if let Ok(mut pending_main) = ctx.pending_main_nav.lock() {
                pending_main.clear();
            }
            ctx.main_nav_active.store(false, Ordering::Release);
            if should_passthrough_external_navigation(&pending_url) {
                if let Ok(mut st) = ctx.local_proxy_auth_retry.lock() {
                    st.note_navigation_finished();
                }
                return Ok(());
            }
            if is_success.as_bool() {
                if let Ok(mut st) = ctx.local_proxy_auth_retry.lock() {
                    st.note_navigation_succeeded();
                }
                let completed_url = if !pending_url.is_empty() {
                    pending_url
                } else {
                    let mut src_raw = PWSTR::null();
                    if sender.Source(&mut src_raw).is_ok() {
                        take_pwstr(src_raw)
                    } else {
                        String::new()
                    }
                };
                if !completed_url.is_empty() && !completed_url.eq_ignore_ascii_case("about:blank") {
                    if let Some(y) = pending_scroll.lock().ok().and_then(|mut g| g.take()) {
                        let script = format!(
                            "(() => {{ try {{ requestAnimationFrame(() => window.scrollTo(0, {y})); setTimeout(() => window.scrollTo(0, {y}), 120); }} catch (_) {{}} }})()"
                        );
                        let _ = sender.ExecuteScript(&HSTRING::from(script), None);
                    }
                }
                return Ok(());
            }
            if let Ok(mut st) = ctx.local_proxy_auth_retry.lock() {
                st.note_navigation_finished();
            }
            handle_navigation_completed_failure(&sender, &args, status.0, pending_url, &ctx);
            Ok(())
        },
    ));
    let mut token = 0i64;
    if let Err(err) = core.add_NavigationCompleted(&nav_completed_handler, &mut token) {
        eprintln!("[aether-webview2] add_NavigationCompleted failed: {err}");
    }
}

#[cfg(test)]
mod external_uri_fail_closed_tests {
    use super::should_cancel_external_navigation_without_interceptor;

    #[test]
    fn allowlisted_external_schemes_fail_closed_without_webview2_18_interceptor() {
        for uri in [
            "mailto:alice@example.com",
            "zoommtg://zoom.us/join?confno=123",
            "slack://open",
            "tel:+15551234567",
        ] {
            assert!(
                should_cancel_external_navigation_without_interceptor(uri, false),
                "{uri} must be canceled when ICoreWebView2_18 interceptor is missing"
            );
            assert!(
                !should_cancel_external_navigation_without_interceptor(uri, true),
                "{uri} may pass to ICoreWebView2_18 handler when interceptor is active"
            );
        }
        assert!(!should_cancel_external_navigation_without_interceptor(
            "https://example.com/",
            false
        ));
    }
}
