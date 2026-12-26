//! WebView2 `WebResourceRequested` filter, Shield cosmetic injection, and CNAME/DoH cloaking.

mod cname_doh;
mod filters;
#[cfg(test)]
mod tests;

#[cfg_attr(not(test), allow(unused_imports))]
pub use cname_doh::clear_cname_caches;
pub(crate) use cname_doh::{bind_cname_doh_lane_router, set_workspace_private_lane_active};
#[cfg(any(target_os = "windows", test))]
use cname_doh::{build_blocked_204_headers, should_skip_cname_lookup};
#[cfg(target_os = "windows")]
use cname_doh::{
    enqueue_cname_lookup, extract_uri_host, CLOAKED_COOKIE_HOSTS, CNAME_CACHE, CNAME_CACHE_TTL,
};
#[cfg(test)]
use cname_doh::{
    parse_dns_wire_cname_chain, parse_doh_json_cname_chain, random_dns_tx_id,
    resolve_cname_chain_via_doh, should_skip_cname_doh_for_proxy, BootstrapDohResolver,
    CloakedCookieHostSet, CnameCache,
};
pub use filters::set_shield_enabled_hint;
#[cfg(test)]
pub use filters::shield_enabled_hint;
#[cfg(test)]
use filters::ShieldStatsCoalescer;
#[cfg(test)]
pub(crate) use filters::SHIELD_STATS_COALESCE_WINDOW;
#[cfg(target_os = "windows")]
use filters::{bump_shield_cosmetic_generation, is_fast_bypass_uri, GLOBAL_SHIELD_ENABLED};
pub(crate) use filters::{
    classify_document_is_main_frame, is_heavy_media_request, HttpsUpgradeLoopGuard,
    PendingMainFrameNav, WEB_RESOURCE_FILTER_PATTERNS,
};
#[cfg(target_os = "windows")]
pub(crate) use filters::{current_shield_cosmetic_generation, emit_shield_stats_changed_coalesced};

use super::AsWebViewRef;
use crate::app_runtime::SharedShield;
use crate::events::UserEvent;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
#[cfg(target_os = "windows")]
use tao::event_loop::EventLoopProxy;

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Environment, ICoreWebView2HttpRequestHeaders,
        ICoreWebView2WebResourceRequest, ICoreWebView2WebResourceRequestedEventArgs,
        ICoreWebView2_2, ICoreWebView2_22, COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    };
    use webview2_com::{
        take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        WebResourceRequestedEventHandler, WebResourceResponseReceivedEventHandler,
    };
    use windows::core::{w, Interface, HSTRING, PWSTR};
    use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
    use windows::Win32::System::Com::IStream;
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    #[derive(Default)]
    struct ScriptSlot {
        generation: u64,
        script_id: Option<String>,
    }

    thread_local! {
        static TAB_GENERIC_SCRIPTS: RefCell<HashMap<String, ScriptSlot>> = RefCell::new(HashMap::new());
    }

    pub(crate) fn cleanup_tab_generic_script(tab_id: &str) {
        TAB_GENERIC_SCRIPTS.with(|m| {
            m.borrow_mut().remove(tab_id);
        });
    }

    /// Creates a COM `IStream` owning a copy of `bytes` for serving `$redirect` surrogate responses.
    fn bytes_to_istream(bytes: &[u8]) -> Option<IStream> {
        // SAFETY: Allocates an `HGLOBAL` of exact `bytes.len()`, copies `bytes` into the locked
        // region, unlocks before transferring ownership to `CreateStreamOnHGlobal(..., true)`, and
        // frees `hglobal` on every failure path.
        unsafe {
            if bytes.is_empty() {
                return CreateStreamOnHGlobal(HGLOBAL::default(), true).ok();
            }
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
            let ptr = GlobalLock(hglobal) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(hglobal);
            match CreateStreamOnHGlobal(hglobal, true) {
                Ok(stream) => {
                    let _ = stream.SetSize(bytes.len() as u64);
                    Some(stream)
                }
                Err(_) => {
                    let _ = GlobalFree(Some(hglobal));
                    None
                }
            }
        }
    }

    fn resource_context_to_str(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
        if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
            "document"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT {
            "script"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE {
            "image"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET {
            "stylesheet"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST {
            "xhr"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH {
            "fetch"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA {
            "media"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT {
            "font"
        } else {
            "other"
        }
    }

    /// Registers or clears the per-tab generic Shield cosmetic/anti-fingerprint script with a
    /// generation counter to avoid async COM script-ID races, and removes `<style id="aether-cosmetic-shield">`
    /// immediately on the live document when disabled/whitelisted.
    pub fn refresh_tab_shield_script_with_js<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: &str,
        cosmetic_js: &str,
    ) {
        bump_shield_cosmetic_generation();
        // SAFETY: Invokes WebView2 COM document-script management on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                return;
            };
            let active = !cosmetic_js.trim().is_empty();
            let (my_gen, prev_id) = TAB_GENERIC_SCRIPTS.with(|m| {
                let mut map = m.borrow_mut();
                let slot = map.entry(tab_id.to_string()).or_default();
                slot.generation = slot.generation.wrapping_add(1);
                (slot.generation, slot.script_id.take())
            });
            if let Some(old_id) = prev_id {
                let _ = core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old_id));
            }
            if !active {
                let _ = webview.wv_eval(
                    "(() => { const el = document.getElementById('aether-cosmetic-shield'); if (el) el.remove(); })()",
                );
                return;
            }
            let tid = tab_id.to_string();
            let core_cb = core.clone();
            let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                move |_hr, id_str| {
                    if !id_str.is_empty() {
                        let stale = TAB_GENERIC_SCRIPTS.with(|m| {
                            let mut map = m.borrow_mut();
                            if let Some(slot) = map.get_mut(&tid) {
                                if slot.generation == my_gen {
                                    slot.script_id = Some(id_str.clone());
                                    return false;
                                }
                            }
                            true
                        });
                        if stale {
                            let _ = core_cb
                                .RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id_str));
                        }
                    }
                    Ok(())
                },
            ));
            let _ = core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(cosmetic_js), &done);
        }
    }

    /// Attaches narrowed `WebResourceRequested` (`http://*`, `https://*`, `aether-chrome://*`)
    enum ReqAction {
        Allow,
        HttpsUpgrade,
        Block(aether_shield::BlockDecision),
        CnameBlock(aether_shield::CnameUncloakDecision),
        HeavyMediaBlock,
    }

    /// Builds and assigns a synthetic `204 No Content` response on `args_ref`.
    ///
    /// # Safety
    /// Must be called on the WebView2 UI STA thread with valid, live `env_ref` and `args_ref`
    /// COM interface references.
    unsafe fn send_204_blocked(
        env_ref: &ICoreWebView2Environment,
        args_ref: &ICoreWebView2WebResourceRequestedEventArgs,
    ) {
        let headers_h = HSTRING::from(build_blocked_204_headers());
        if let Ok(resp) = env_ref.CreateWebResourceResponse(None, 204, w!("No Content"), &headers_h)
        {
            let _ = args_ref.SetResponse(&resp);
        }
    }

    /// Registers narrowed `WebResourceRequested` URL patterns on `core`.
    ///
    /// # Safety
    /// Must be called on the WebView2 UI STA thread with a valid, initialized `ICoreWebView2`.
    unsafe fn register_web_resource_filters(core: &ICoreWebView2) {
        // Narrow WebResourceRequested filters so data:/blob:/about: never cross the COM STA boundary.
        let core22_opt = core.cast::<ICoreWebView2_22>().ok();
        for pattern in WEB_RESOURCE_FILTER_PATTERNS {
            let pattern_h = HSTRING::from(*pattern);
            if let Some(ref core22) = core22_opt {
                let _ = core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &pattern_h,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                );
            } else {
                let _ = core.AddWebResourceRequestedFilter(
                    &pattern_h,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                );
            }
        }
    }

    /// Attaches `WebResourceResponseReceived` to track main-frame HTTP redirect chains.
    ///
    /// # Safety
    /// Must be called on the WebView2 UI STA thread with a valid, initialized `ICoreWebView2`.
    unsafe fn attach_response_redirect_tracker(
        core: &ICoreWebView2,
        current_top_url: Arc<Mutex<String>>,
        pending_main_nav: Arc<Mutex<PendingMainFrameNav>>,
        main_nav_active: Arc<AtomicBool>,
    ) {
        let Ok(core2) = core.cast::<ICoreWebView2_2>() else {
            return;
        };
        let resp_handler =
            WebResourceResponseReceivedEventHandler::create(Box::new(move |_sender, args| {
                // Fast zero-COM-call bypass for all steady-state subresource responses when no
                // main-frame navigation is currently in flight.
                if !main_nav_active.load(Ordering::Acquire) {
                    return Ok(());
                }
                let Some(args) = args else {
                    return Ok(());
                };
                let Ok(resp) = args.Response() else {
                    return Ok(());
                };
                let mut status_code = 0i32;
                if resp.StatusCode(&mut status_code).is_err()
                    || !matches!(status_code, 301 | 302 | 303 | 307 | 308)
                {
                    return Ok(());
                }
                let Ok(req) = args.Request() else {
                    return Ok(());
                };
                let mut req_uri_raw = PWSTR::null();
                if req.Uri(&mut req_uri_raw).is_err() {
                    return Ok(());
                }
                let req_uri = take_pwstr(req_uri_raw);
                let now = Instant::now();
                let nav_top = current_top_url
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or_default();
                let is_candidate = pending_main_nav
                    .lock()
                    .map(|p| p.is_main_frame_candidate(&req_uri, &nav_top, now))
                    .unwrap_or(false);
                if !is_candidate {
                    return Ok(());
                }
                let Ok(headers) = resp.Headers() else {
                    return Ok(());
                };
                let mut loc_raw = PWSTR::null();
                if headers.GetHeader(w!("Location"), &mut loc_raw).is_err() {
                    return Ok(());
                }
                let location = take_pwstr(loc_raw);
                if let Ok(mut pending) = pending_main_nav.lock() {
                    pending.record_redirect_if_main_frame(&req_uri, &nav_top, &location, now);
                }
                Ok(())
            }));
        let mut resp_tok = 0i64;
        let _ = core2.add_WebResourceResponseReceived(&resp_handler, &mut resp_tok);
    }

    /// Determines whether a `WebResourceRequested` call is a main-frame document request and
    /// resolves the effective source URL for Shield matching.
    ///
    /// # Safety
    /// Must be called on the WebView2 UI STA thread with valid `sender` and `request` COM pointers
    /// from an active `WebResourceRequested` callback.
    unsafe fn resolve_frame_and_source<'a>(
        sender: &Option<ICoreWebView2>,
        request: &ICoreWebView2WebResourceRequest,
        req_headers_cache: &mut Option<Option<ICoreWebView2HttpRequestHeaders>>,
        pending_nav_req: &Mutex<PendingMainFrameNav>,
        res_type: &str,
        uri: &'a str,
        nav_top: String,
    ) -> (bool, std::borrow::Cow<'a, str>) {
        let uri_no_frag = uri.split('#').next().unwrap_or(uri);
        let nav_top_no_frag = nav_top.split('#').next().unwrap_or(&nav_top);
        let mut referer_loaded = false;
        let mut referer_cache: Option<String> = None;
        let mut source_loaded = false;
        let mut source_cache = String::new();

        let is_main_frame = if res_type == "document" {
            let pending_hit = if !nav_top_no_frag.is_empty() && uri_no_frag == nav_top_no_frag {
                false
            } else {
                pending_nav_req
                    .lock()
                    .map(|mut p| p.contains(uri_no_frag, Instant::now()))
                    .unwrap_or(false)
            };
            if !pending_hit && (nav_top_no_frag.is_empty() || uri_no_frag != nav_top_no_frag) {
                referer_loaded = true;
                let hdrs = req_headers_cache
                    .get_or_insert_with(|| request.Headers().ok())
                    .as_ref();
                referer_cache = hdrs
                    .and_then(|h| {
                        let mut ref_raw = PWSTR::null();
                        h.GetHeader(w!("Referer"), &mut ref_raw)
                            .ok()
                            .map(|_| take_pwstr(ref_raw))
                    })
                    .filter(|s| !s.is_empty());
                if referer_cache.is_none() {
                    source_loaded = true;
                    source_cache = sender
                        .as_ref()
                        .and_then(|s| {
                            let mut src_raw = PWSTR::null();
                            s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                        })
                        .unwrap_or_default();
                }
            }
            let src_no_frag = source_cache.split('#').next().unwrap_or(&source_cache);
            classify_document_is_main_frame(
                res_type,
                uri_no_frag,
                nav_top_no_frag,
                pending_hit,
                referer_cache.as_deref(),
                Some(src_no_frag),
            )
        } else {
            false
        };

        let source_url: std::borrow::Cow<'a, str> = if is_main_frame {
            std::borrow::Cow::Borrowed(uri)
        } else if !nav_top.is_empty() {
            std::borrow::Cow::Owned(nav_top)
        } else {
            if !source_loaded {
                source_cache = sender
                    .as_ref()
                    .and_then(|s| {
                        let mut src_raw = PWSTR::null();
                        s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                    })
                    .unwrap_or_default();
            }
            if !source_cache.is_empty() && source_cache != "about:blank" {
                std::borrow::Cow::Owned(source_cache)
            } else {
                if !referer_loaded {
                    let hdrs = req_headers_cache
                        .get_or_insert_with(|| request.Headers().ok())
                        .as_ref();
                    referer_cache = hdrs
                        .and_then(|h| {
                            let mut ref_raw = PWSTR::null();
                            h.GetHeader(w!("Referer"), &mut ref_raw)
                                .ok()
                                .map(|_| take_pwstr(ref_raw))
                        })
                        .filter(|s| !s.is_empty());
                }
                std::borrow::Cow::Owned(referer_cache.unwrap_or_default())
            }
        };
        (is_main_frame, source_url)
    }

    struct ShieldEvalInput<'a> {
        shield_req: &'a SharedShield,
        https_loop_guard: &'a Mutex<HttpsUpgradeLoopGuard>,
        tab_id_req: &'a str,
        is_private: bool,
        uri: &'a str,
        is_http: bool,
        is_main_frame: bool,
        res_type: &'a str,
        source_url: &'a str,
        is_heavy_media: bool,
        req_host: Option<&'a str>,
        cached_cname_chain: Option<&'a [String]>,
        strip_cookie_hdr: bool,
        now_instant: Instant,
    }

    fn evaluate_shield_request(
        input: ShieldEvalInput<'_>,
    ) -> (bool, bool, Option<(String, String, String)>, ReqAction) {
        let mut strip_cookie_hdr = input.strip_cookie_hdr;
        let mut cname_miss_doh = None;
        let (send_gpc, action) = input
            .shield_req
            .read()
            .ok()
            .map(|s| {
                let gpc = input.res_type == "document" && s.should_send_gpc_for(input.uri);
                if input.is_main_frame && input.is_http && s.is_https_only_for(input.uri) {
                    let allow_upgrade = input
                        .https_loop_guard
                        .lock()
                        .map(|mut lg| lg.allow_upgrade_at(input.uri, input.now_instant))
                        .unwrap_or(false);
                    if allow_upgrade {
                        s.record_https_upgrade();
                        return (gpc, ReqAction::HttpsUpgrade);
                    }
                }
                let dec = s.check_request_with_frame(
                    input.uri,
                    input.res_type,
                    input.source_url,
                    Some(input.tab_id_req),
                    input.is_main_frame,
                );
                if dec.blocked {
                    return (gpc, ReqAction::Block(dec));
                }
                if !input.is_private {
                    if let Some(host) = input.req_host.filter(|h| !should_skip_cname_lookup(h)) {
                        match input.cached_cname_chain {
                            Some(chain) if !chain.is_empty() => {
                                let refs: Vec<&str> = chain.iter().map(String::as_str).collect();
                                let cname_dec = s.evaluate_cname_chain(
                                    input.uri,
                                    input.source_url,
                                    input.res_type,
                                    &refs,
                                );
                                if cname_dec.should_strip_set_cookie {
                                    strip_cookie_hdr = true;
                                    CLOAKED_COOKIE_HOSTS.mark_at(
                                        host,
                                        CNAME_CACHE_TTL,
                                        input.now_instant,
                                    );
                                }
                                if cname_dec.blocked {
                                    return (gpc, ReqAction::CnameBlock(cname_dec));
                                }
                            }
                            Some(_) => {}
                            None if s.config().doh_enabled => {
                                cname_miss_doh = Some((
                                    host.to_string(),
                                    s.config().doh_provider.clone(),
                                    s.config().doh_custom_url.clone(),
                                ));
                            }
                            None => {}
                        }
                    }
                }
                if input.is_heavy_media
                    && !s.is_whitelisted(input.source_url)
                    && !s.is_whitelisted(input.uri)
                {
                    return (gpc, ReqAction::HeavyMediaBlock);
                }
                (gpc, ReqAction::Allow)
            })
            .unwrap_or((false, ReqAction::Allow));
        (send_gpc, strip_cookie_hdr, cname_miss_doh, action)
    }

    struct RequestActionCtx<'a> {
        env: Option<&'a ICoreWebView2Environment>,
        args: &'a ICoreWebView2WebResourceRequestedEventArgs,
        pending_nav_req: &'a Mutex<PendingMainFrameNav>,
        main_nav_active_req: &'a AtomicBool,
        proxy_req: &'a EventLoopProxy<UserEvent>,
        tab_id_req: &'a str,
        uri: String,
        res_type: &'a str,
        is_main_frame: bool,
    }

    /// Applies the resolved Shield `ReqAction` to the live `WebResourceRequested` COM event.
    ///
    /// # Safety
    /// Must be called on the WebView2 UI STA thread with valid `ctx.env` and `ctx.args` COM
    /// references scoped to the active `WebResourceRequested` callback.
    unsafe fn apply_request_action(action: ReqAction, ctx: RequestActionCtx<'_>) {
        let RequestActionCtx {
            env,
            args,
            pending_nav_req,
            main_nav_active_req,
            proxy_req,
            tab_id_req,
            uri,
            res_type,
            is_main_frame,
        } = ctx;
        let emit_resource_type = || {
            if !is_main_frame && res_type == "document" {
                "subdocument".to_string()
            } else {
                res_type.to_string()
            }
        };
        match action {
            ReqAction::Allow => {}
            ReqAction::HttpsUpgrade => {
                if let Some(env) = env {
                    let upgraded = format!("https://{}", &uri[7..]);
                    if let Ok(mut pending) = pending_nav_req.lock() {
                        pending.start_navigation(&upgraded, true, Instant::now());
                        main_nav_active_req.store(true, Ordering::Release);
                    }
                    let headers_h =
                        HSTRING::from(format!("Location: {upgraded}\r\nCache-Control: no-store"));
                    if let Ok(resp) = env.CreateWebResourceResponse(
                        None,
                        307,
                        w!("Temporary Redirect"),
                        &headers_h,
                    ) {
                        let _ = args.SetResponse(&resp);
                        emit_shield_stats_changed_coalesced(proxy_req);
                    }
                }
            }
            ReqAction::HeavyMediaBlock => {
                if let Some(env) = env {
                    send_204_blocked(env, args);
                }
            }
            ReqAction::CnameBlock(cname_dec) => {
                if let Some(env) = env {
                    send_204_blocked(env, args);
                }
                let matched_cname = cname_dec
                    .matched_cname
                    .unwrap_or_else(|| "unknown".to_string());
                let rule_desc = match cname_dec.rule {
                    Some(rule) => format!("cname-uncloak:{matched_cname} ({rule})"),
                    None => format!("cname-uncloak:{matched_cname}"),
                };
                let _ = proxy_req.send_event(UserEvent::ShieldBlockedRequest {
                    tab_id: tab_id_req.to_string(),
                    url: uri,
                    resource_type: emit_resource_type(),
                    category: cname_dec.category.unwrap_or_else(|| "tracker".to_string()),
                    rule_matched: rule_desc,
                    timestamp: aether_core::models::now_millis(),
                });
                emit_shield_stats_changed_coalesced(proxy_req);
            }
            ReqAction::Block(dec) => {
                if let Some(env) = env {
                    let mut served_surrogate = false;
                    if let (Some(mime), Some(bytes)) =
                        (dec.redirect_mime.as_deref(), dec.redirect_bytes())
                    {
                        if let Some(stream) = bytes_to_istream(&bytes) {
                            let headers_h = HSTRING::from(format!(
                                "Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"
                            ));
                            if let Ok(resp) =
                                env.CreateWebResourceResponse(&stream, 200, w!("OK"), &headers_h)
                            {
                                let _ = args.SetResponse(&resp);
                                served_surrogate = true;
                            }
                        }
                    }
                    if !served_surrogate {
                        send_204_blocked(env, args);
                    }
                }
                let _ = proxy_req.send_event(UserEvent::ShieldBlockedRequest {
                    tab_id: tab_id_req.to_string(),
                    url: uri,
                    resource_type: emit_resource_type(),
                    category: dec.category.unwrap_or_else(|| "ad".to_string()),
                    rule_matched: dec.rule.unwrap_or_else(|| "filter".to_string()),
                    timestamp: aether_core::models::now_millis(),
                });
                emit_shield_stats_changed_coalesced(proxy_req);
            }
        }
    }

    pub(crate) struct ResourceFilterCtx {
        pub(crate) tab_id: String,
        pub(crate) is_private: bool,
        pub(crate) shield: Arc<SharedShield>,
        pub(crate) current_top_url: Arc<Mutex<String>>,
        pub(crate) pending_main_nav: Arc<Mutex<PendingMainFrameNav>>,
        pub(crate) main_nav_active: Arc<AtomicBool>,
        pub(crate) https_loop_guard: Arc<Mutex<HttpsUpgradeLoopGuard>>,
        pub(crate) block_heavy_media: Arc<AtomicBool>,
        pub(crate) proxy: EventLoopProxy<UserEvent>,
    }

    /// Attaches narrowed `WebResourceRequested` and fast-gated `WebResourceResponseReceived`
    /// COM handlers on a tab WebView2.
    ///
    /// # Safety
    /// Must be called on the WebView2 UI STA thread with a valid `ICoreWebView2` interface pointer.
    pub(crate) unsafe fn attach_resource_filter(core: &ICoreWebView2, ctx: ResourceFilterCtx) {
        let ResourceFilterCtx {
            tab_id,
            is_private,
            shield,
            current_top_url,
            pending_main_nav,
            main_nav_active,
            https_loop_guard,
            block_heavy_media,
            proxy,
        } = ctx;
        if let Ok(guard) = shield.read() {
            set_shield_enabled_hint(guard.config().enabled);
        }
        register_web_resource_filters(core);
        let env = core
            .cast::<ICoreWebView2_2>()
            .ok()
            .and_then(|c2| c2.Environment().ok());
        attach_response_redirect_tracker(
            core,
            current_top_url.clone(),
            pending_main_nav.clone(),
            main_nav_active.clone(),
        );

        let tab_id_req = tab_id;
        let req_handler =
            WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let Ok(request) = args.Request() else {
                    return Ok(());
                };
                let mut uri_raw = PWSTR::null();
                if request.Uri(&mut uri_raw).is_err() {
                    return Ok(());
                }
                let uri = take_pwstr(uri_raw);
                if super::super::navigation_gate::is_chrome_scheme_uri(&uri) {
                    if let Some(ref env) = env {
                        if let Ok(resp) = env.CreateWebResourceResponse(
                            None,
                            403,
                            w!("Forbidden"),
                            w!("Content-Type: text/plain\r\nCache-Control: no-store"),
                        ) {
                            let _ = args.SetResponse(&resp);
                        }
                    }
                    return Ok(());
                }

                let shield_enabled = GLOBAL_SHIELD_ENABLED.load(Ordering::Acquire);
                let heavy_media_enabled = block_heavy_media.load(Ordering::Relaxed);
                if !shield_enabled && !heavy_media_enabled {
                    return Ok(());
                }
                let is_http = uri
                    .get(..7)
                    .is_some_and(|p| p.eq_ignore_ascii_case("http://"));
                let is_https = uri
                    .get(..8)
                    .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
                if !is_http && !is_https {
                    return Ok(());
                }
                if is_fast_bypass_uri(&uri) {
                    return Ok(());
                }

                let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                let _ = args.ResourceContext(&mut ctx);
                let res_type = resource_context_to_str(ctx);
                if !shield_enabled {
                    if heavy_media_enabled && is_heavy_media_request(res_type, &uri) {
                        if let Some(ref env) = env {
                            send_204_blocked(env, &args);
                        }
                    }
                    return Ok(());
                }

                let nav_top = current_top_url
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or_default();
                let mut req_headers_cache: Option<Option<ICoreWebView2HttpRequestHeaders>> = None;
                let (is_main_frame, source_url) = resolve_frame_and_source(
                    &sender,
                    &request,
                    &mut req_headers_cache,
                    &pending_main_nav,
                    res_type,
                    &uri,
                    nav_top,
                );
                let is_heavy_media =
                    heavy_media_enabled && !is_main_frame && is_heavy_media_request(res_type, &uri);
                let req_host = extract_uri_host(&uri);
                let now_instant = Instant::now();
                // Private/Tor tabs never read or populate shared CNAME/cloaked-cookie caches.
                let cached_cname_chain = if is_private {
                    None
                } else {
                    req_host
                        .as_deref()
                        .filter(|h| !should_skip_cname_lookup(h))
                        .and_then(|h| CNAME_CACHE.lookup_at(h, now_instant))
                };
                let initial_strip_cookie = !is_private
                    && req_host
                        .as_deref()
                        .is_some_and(|h| CLOAKED_COOKIE_HOSTS.is_marked_at(h, now_instant));

                let (send_gpc, strip_cookie_hdr, cname_miss_doh, action) =
                    evaluate_shield_request(ShieldEvalInput {
                        shield_req: &shield,
                        https_loop_guard: &https_loop_guard,
                        tab_id_req: &tab_id_req,
                        is_private,
                        uri: &uri,
                        is_http,
                        is_main_frame,
                        res_type,
                        source_url: &source_url,
                        is_heavy_media,
                        req_host: req_host.as_deref(),
                        cached_cname_chain: cached_cname_chain.as_deref(),
                        strip_cookie_hdr: initial_strip_cookie,
                        now_instant,
                    });
                if !is_private {
                    if let Some((host, provider, custom_url)) = cname_miss_doh {
                        enqueue_cname_lookup(&host, true, provider, custom_url);
                    }
                }
                if send_gpc || strip_cookie_hdr {
                    if let Some(hdrs) = req_headers_cache
                        .get_or_insert_with(|| request.Headers().ok())
                        .as_ref()
                    {
                        if send_gpc {
                            let _ = hdrs.SetHeader(w!("Sec-GPC"), w!("1"));
                        }
                        if strip_cookie_hdr {
                            let _ = hdrs.RemoveHeader(w!("Cookie"));
                        }
                    }
                }
                apply_request_action(
                    action,
                    RequestActionCtx {
                        env: env.as_ref(),
                        args: &args,
                        pending_nav_req: &pending_main_nav,
                        main_nav_active_req: &main_nav_active,
                        proxy_req: &proxy,
                        tab_id_req: &tab_id_req,
                        uri,
                        res_type,
                        is_main_frame,
                    },
                );
                Ok(())
            }));
        let mut token = 0i64;
        let _ = core.add_WebResourceRequested(&req_handler, &mut token);
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;
    pub fn refresh_tab_shield_script_with_js<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _tab_id: &str,
        _cosmetic_js: &str,
    ) {
    }
}

pub use imp::refresh_tab_shield_script_with_js;
#[cfg(target_os = "windows")]
pub(crate) use imp::{attach_resource_filter, cleanup_tab_generic_script, ResourceFilterCtx};
