#[cfg(target_os = "windows")]
mod handler;
mod policy;
#[cfg(target_os = "windows")]
mod protocol;
#[cfg(not(target_os = "windows"))]
mod stub;
#[cfg(test)]
mod tests;

pub(crate) use policy::{canonical_permission_origin, is_launchable_external_protocol_uri};
#[cfg(test)]
pub(crate) use policy::{
    is_blocked_external_scheme, resolve_external_uri_action,
    resolve_external_uri_action_with_fallback, resolve_permission_decision, ExternalUriAction,
    MAX_EXTERNAL_URI_LEN,
};
pub use policy::{PermissionsStore, ResolvedPermissionInfo};

#[cfg(all(target_os = "windows", test))]
pub(in crate::webview2_hooks) use handler::permission_kind_to_str;
#[cfg(target_os = "windows")]
pub use handler::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
};
#[cfg(target_os = "windows")]
pub(in crate::webview2_hooks) use handler::{
    handle_external_uri_from_new_window, register_tab_context, unregister_tab_context,
};

#[cfg(not(target_os = "windows"))]
pub use stub::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
};
