mod oauth_popups;
mod policy;
mod state;

#[cfg(target_os = "windows")]
mod handlers;
#[cfg(target_os = "windows")]
mod nav_lifecycle;
#[cfg(target_os = "windows")]
mod new_window;
#[cfg(target_os = "windows")]
mod page_events;

#[cfg(test)]
mod tests;

pub use oauth_popups::{cancel_pending_oauth_popups_for_tab, complete_oauth_popup};
pub(crate) use policy::is_file_scheme_uri;
#[cfg(any(target_os = "windows", test))]
pub(crate) use policy::LocalProxyAuthRetryState;
pub use policy::{build_aether_error_url, is_chrome_scheme_uri};
#[cfg(test)]
pub(crate) use policy::{
    decide_new_window_policy, is_allowed_local_file_uri, is_trusted_oauth_popup_url,
    should_ignore_superseded_nav_failure, should_open_new_window_in_background,
    should_passthrough_external_navigation, wrap_site_delta_script, NewWindowPolicy,
    SiteDeltaTracker, LOCAL_PROXY_AUTH_SUPPRESS_WINDOW, MAX_SUPPRESSED_PROXY_AUTH_COMPLETIONS,
    WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
};
#[cfg(test)]
pub use state::get_or_create_local_file_slot;
pub use state::{
    add_bounce_protected_origin, bounce_tracker_status, clear_allowed_local_file_for_tab,
    clear_bounce_tracker, clear_recent_background_link_click, prune_bounce_tab,
    record_recent_background_link_click, register_tab_workspace_id, remove_bounce_protected_origin,
    reset_allowed_local_file_for_tab, set_allowed_local_file_for_tab, take_due_bounce_purges,
    unregister_tab_workspace_id, DEFAULT_BOUNCE_PURGE_MIN_AGE_MS,
};
#[cfg(test)]
pub use state::{record_bounce_navigation, record_bounce_user_gesture};
#[cfg(test)]
pub(crate) use state::{
    record_recent_background_link_click_at, take_recent_background_link_click_at,
};

#[cfg(target_os = "windows")]
pub(super) use handlers::{attach_navigation_handlers, NavigationHandlersCfg};
