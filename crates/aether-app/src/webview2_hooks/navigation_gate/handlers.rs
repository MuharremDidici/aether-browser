use super::super::resource_filter;
use super::nav_lifecycle::{
    attach_frame_navigation_starting_handler, attach_navigation_completed_handler,
    attach_navigation_starting_handler, NavScriptState, NavigationCompletedCtx,
    NavigationStartingCtx,
};
use super::new_window::{attach_new_window_handler, NewWindowCtx};
use super::page_events::{attach_dom_content_loaded_handler, attach_source_changed_handler};
use super::policy::SiteDeltaTracker;
use super::state::{get_or_create_local_file_slot, register_tab_workspace_id};
use crate::app_runtime::SharedShield;
use crate::events::UserEvent;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

/// Parameters bundle for [`attach_navigation_handlers`].
pub(in crate::webview2_hooks) struct NavigationHandlersCfg {
    pub(in crate::webview2_hooks) tab_id: String,
    pub(in crate::webview2_hooks) window_id: WindowId,
    pub(in crate::webview2_hooks) workspace_id: String,
    pub(in crate::webview2_hooks) is_private: bool,
    pub(in crate::webview2_hooks) initial_scroll_y: Option<u32>,
    pub(in crate::webview2_hooks) allowed_user_local_file: Option<String>,
    pub(in crate::webview2_hooks) shield: Arc<SharedShield>,
    pub(in crate::webview2_hooks) boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    pub(in crate::webview2_hooks) current_top_url: Arc<Mutex<String>>,
    pub(in crate::webview2_hooks) pending_main_nav:
        Arc<Mutex<resource_filter::PendingMainFrameNav>>,
    pub(in crate::webview2_hooks) main_nav_active: Arc<AtomicBool>,
    pub(in crate::webview2_hooks) https_loop_guard:
        Arc<Mutex<resource_filter::HttpsUpgradeLoopGuard>>,
    pub(in crate::webview2_hooks) local_proxy_auth_retry:
        Arc<Mutex<super::policy::LocalProxyAuthRetryState>>,
    pub(in crate::webview2_hooks) proxy: EventLoopProxy<UserEvent>,
}

/// Attaches navigation, source-change, DOM-content-loaded, and new-window handlers to a tab WebView2.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid initialized `ICoreWebView2`.
pub(in crate::webview2_hooks) unsafe fn attach_navigation_handlers(
    core: &ICoreWebView2,
    cfg: NavigationHandlersCfg,
) {
    let NavigationHandlersCfg {
        tab_id,
        window_id,
        workspace_id,
        is_private,
        initial_scroll_y,
        allowed_user_local_file,
        shield,
        boost_css_map,
        current_top_url,
        pending_main_nav,
        main_nav_active,
        https_loop_guard,
        local_proxy_auth_retry,
        proxy,
    } = cfg;
    register_tab_workspace_id(&tab_id, &workspace_id);
    let pending_nav: Arc<Mutex<(u64, String)>> = Arc::new(Mutex::new((0, String::new())));
    let local_file_slot = get_or_create_local_file_slot(&tab_id, allowed_user_local_file);
    let site_delta_tracker: Arc<Mutex<SiteDeltaTracker>> =
        Arc::new(Mutex::new(SiteDeltaTracker::default()));
    let nav_script_state = Arc::new(Mutex::new(NavScriptState::default()));
    let fallback_gen = Arc::new(AtomicU64::new(0));

    attach_navigation_starting_handler(
        core,
        NavigationStartingCtx {
            tab_id: tab_id.clone(),
            shield: shield.clone(),
            proxy: proxy.clone(),
            current_top_url: current_top_url.clone(),
            pending_nav: pending_nav.clone(),
            pending_main_nav: pending_main_nav.clone(),
            main_nav_active: main_nav_active.clone(),
            https_loop_guard,
            local_file_slot,
            site_delta_tracker: site_delta_tracker.clone(),
            nav_script_state,
            local_proxy_auth_retry: local_proxy_auth_retry.clone(),
            fallback_gen: fallback_gen.clone(),
        },
    );
    attach_frame_navigation_starting_handler(core, tab_id.clone(), shield.clone(), proxy.clone());
    attach_navigation_completed_handler(
        core,
        NavigationCompletedCtx {
            tab_id: tab_id.clone(),
            initial_scroll_y,
            proxy: proxy.clone(),
            current_top_url: current_top_url.clone(),
            pending_nav,
            pending_main_nav,
            main_nav_active,
            local_proxy_auth_retry,
            fallback_gen,
        },
    );
    attach_source_changed_handler(
        core,
        &tab_id,
        shield.clone(),
        current_top_url,
        site_delta_tracker.clone(),
        proxy.clone(),
    );
    attach_dom_content_loaded_handler(core, shield.clone(), boost_css_map, site_delta_tracker);
    attach_new_window_handler(
        core,
        NewWindowCtx {
            tab_id,
            window_id,
            workspace_id,
            is_private,
            shield,
            proxy,
        },
    );
}
