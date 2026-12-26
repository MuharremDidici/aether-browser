#[cfg(target_os = "windows")]
mod handler;
mod policy;
#[cfg(target_os = "windows")]
mod protocol;
#[cfg(not(target_os = "windows"))]
mod stub;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use policy::{
    apply_top_frame_origin_guard, can_enqueue_pending_permission, is_blocked_external_scheme,
    open_external_permission_key, resolve_external_uri_action,
    resolve_external_uri_action_with_fallback, resolve_external_uri_action_with_gesture,
    resolve_permission_decision, ExternalUriAction, MAX_EXTERNAL_URI_LEN,
    MAX_PENDING_PERMISSIONS_PER_TAB,
};
pub(crate) use policy::{canonical_permission_origin, is_launchable_external_protocol_uri};
pub use policy::{PermissionsStore, ResolvedPermissionInfo};

#[cfg(all(target_os = "windows", test))]
pub(in crate::webview2_hooks) use handler::permission_kind_to_str;
#[cfg(target_os = "windows")]
pub use handler::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
};
#[cfg(target_os = "windows")]
pub(in crate::webview2_hooks) use handler::{
    is_external_uri_interceptor_active, register_tab_context, unregister_tab_context,
};

#[cfg(not(target_os = "windows"))]
pub(in crate::webview2_hooks) use stub::is_external_uri_interceptor_active;
#[cfg(not(target_os = "windows"))]
pub use stub::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
};
