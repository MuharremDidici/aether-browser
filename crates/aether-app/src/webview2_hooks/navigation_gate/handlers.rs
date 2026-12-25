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

/// Attaches navigation, source-change, DOM-content-loaded, and new-window handlers to a tab WebView2.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid initialized `ICoreWebView2`.
#[allow(clippy::too_many_arguments)]
pub(in crate::webview2_hooks) unsafe fn attach_navigation_handlers(
    core: &ICoreWebView2,
    tab_id: &str,
    window_id: WindowId,
    workspace_id: String,
    is_private: bool,
    initial_scroll_y: Option<u32>,
    allowed_user_local_file: Option<String>,
    shield: Arc<SharedShield>,
    boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    current_top_url: Arc<Mutex<String>>,
    pending_main_nav: Arc<Mutex<resource_filter::PendingMainFrameNav>>,
    main_nav_active: Arc<AtomicBool>,
    https_loop_guard: Arc<Mutex<resource_filter::HttpsUpgradeLoopGuard>>,
    local_proxy_auth_retry: Arc<Mutex<super::policy::LocalProxyAuthRetryState>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    register_tab_workspace_id(tab_id, &workspace_id);
    let pending_nav: Arc<Mutex<(u64, String)>> = Arc::new(Mutex::new((0, String::new())));
    let local_file_slot = get_or_create_local_file_slot(tab_id, allowed_user_local_file);
    let site_delta_tracker: Arc<Mutex<SiteDeltaTracker>> =
        Arc::new(Mutex::new(SiteDeltaTracker::default()));
    let nav_script_state = Arc::new(Mutex::new(NavScriptState::default()));
    let fallback_gen = Arc::new(AtomicU64::new(0));

    attach_navigation_starting_handler(
        core,
        NavigationStartingCtx {
            tab_id: tab_id.to_string(),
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
    attach_frame_navigation_starting_handler(
        core,
        tab_id.to_string(),
        shield.clone(),
        proxy.clone(),
    );
    attach_navigation_completed_handler(
        core,
        NavigationCompletedCtx {
            tab_id: tab_id.to_string(),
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
        tab_id,
        shield.clone(),
        current_top_url,
        site_delta_tracker.clone(),
        proxy.clone(),
    );
    attach_dom_content_loaded_handler(core, shield.clone(), boost_css_map, site_delta_tracker);
    attach_new_window_handler(
        core,
        NewWindowCtx {
            tab_id: tab_id.to_string(),
            window_id,
            workspace_id,
            is_private,
            shield,
            proxy,
        },
    );
}
