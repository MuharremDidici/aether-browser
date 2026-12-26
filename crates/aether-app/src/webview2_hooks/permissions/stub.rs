use super::super::AsWebViewRef;
use super::{PermissionsStore, ResolvedPermissionInfo};

pub fn attach_permission_handler<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _permissions_store: PermissionsStore,
    _is_private: bool,
) {
}

pub fn resolve_pending_permission(
    _request_id: &str,
    _allow: bool,
) -> Option<ResolvedPermissionInfo> {
    None
}

pub fn cancel_pending_permissions_for_tab(_tab_id: &str) {}

pub(in crate::webview2_hooks) fn is_external_uri_interceptor_active(_tab_id: &str) -> bool {
    false
}
