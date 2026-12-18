use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPermissionInfo {
    pub origin: String,
    pub permission: String,
    pub is_private: bool,
}

/// Shared per-origin permission store keyed by `(origin, permission_kind)` -> `"allow" | "deny" | "ask"`.
pub type PermissionsStore = Arc<Mutex<HashMap<(String, String), String>>>;

/// Extracts a canonical `http://` or `https://` origin for permission storage and lookup.
/// Rejects opaque `"null"`, `data:`, `file:`, `about:`, and malformed origins so sandboxed
/// iframes or local/data documents cannot match persisted `"null"` grants.
pub(crate) fn canonical_permission_origin(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let origin = parsed.origin().ascii_serialization();
    if origin.is_empty() || origin == "null" {
        return None;
    }
    let inner = if parsed.scheme().eq_ignore_ascii_case("blob") {
        url::Url::parse(parsed.path()).ok()?
    } else {
        parsed
    };
    if !matches!(inner.scheme(), "http" | "https") {
        return None;
    }
    if inner.host_str().map(str::is_empty).unwrap_or(true) {
        return None;
    }
    Some(origin)
}

/// Rejects external protocol URIs that expose local script execution, arbitrary file open,
/// or known Windows OS handler abuse paths.
pub(crate) fn is_blocked_external_scheme(raw_uri: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_uri.trim()) else {
        return true;
    };
    matches!(
        parsed.scheme().to_ascii_lowercase().as_str(),
        "javascript"
            | "vbscript"
            | "jscript"
            | "data"
            | "file"
            | "blob"
            | "about"
            | "aether"
            | "ms-msdt"
            | "search-ms"
            | "ms-appinstaller"
            | "ms-cxh"
            | "shell"
            | "smb"
    )
}

/// Resolves an immediate permission decision for `(origin, perm_name)`.
/// Private tabs auto-deny sensitive capabilities and never inherit persistent `"allow"` entries.
pub(crate) fn resolve_permission_decision(
    permissions: &HashMap<(String, String), String>,
    origin: &str,
    perm_name: &str,
    sensitive_in_private: bool,
    is_private: bool,
) -> Option<String> {
    let Some(canonical_origin) = canonical_permission_origin(origin) else {
        return Some("deny".to_string());
    };
    if is_private {
        return if sensitive_in_private {
            Some("deny".to_string())
        } else {
            None
        };
    }
    permissions
        .get(&(canonical_origin.clone(), perm_name.to_string()))
        .cloned()
        .or_else(|| {
            let legacy = match perm_name {
                "clipboard-read" => Some("clipboard"),
                "media" => Some("autoplay"),
                _ => None,
            }?;
            permissions
                .get(&(canonical_origin, legacy.to_string()))
                .cloned()
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExternalUriAction {
    Allow,
    Deny,
    Prompt(String),
}

/// Evaluates whether an external URI scheme launch should be allowed, denied, or deferred to Aether's
/// `"openExternal"` permission prompt. Never falls through to an unprompted native launch.
pub(crate) fn resolve_external_uri_action(
    permissions: &HashMap<(String, String), String>,
    is_private: bool,
    initiating_origin: &str,
    uri: &str,
) -> ExternalUriAction {
    if is_private || is_blocked_external_scheme(uri) {
        return ExternalUriAction::Deny;
    }
    let origin = if !initiating_origin.trim().is_empty() {
        canonical_permission_origin(initiating_origin)
    } else {
        canonical_permission_origin(uri)
    };
    let Some(origin) = origin else {
        return ExternalUriAction::Deny;
    };
    match permissions
        .get(&(origin.clone(), "openExternal".to_string()))
        .map(String::as_str)
    {
        Some("allow") => ExternalUriAction::Allow,
        Some("deny") => ExternalUriAction::Deny,
        _ => ExternalUriAction::Prompt(origin),
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::super::AsWebViewRef;
    use super::PermissionsStore;
    use crate::events::UserEvent;
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use tao::event_loop::EventLoopProxy;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Deferral, ICoreWebView2LaunchingExternalUriSchemeEventArgs,
        ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2_18, COREWEBVIEW2_PERMISSION_KIND,
        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY, COREWEBVIEW2_PERMISSION_KIND_CAMERA,
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE,
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS,
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES,
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS,
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS,
        COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
        COREWEBVIEW2_PERMISSION_STATE_DEFAULT, COREWEBVIEW2_PERMISSION_STATE_DENY,
    };
    use webview2_com::{
        take_pwstr, LaunchingExternalUriSchemeEventHandler, NavigationStartingEventHandler,
        PermissionRequestedEventHandler,
    };
    use windows::core::{Interface, PWSTR};

    enum PendingPermissionTarget {
        Permission(ICoreWebView2PermissionRequestedEventArgs),
        ExternalUri(ICoreWebView2LaunchingExternalUriSchemeEventArgs),
    }

    struct PendingPermission {
        tab_id: String,
        origin: String,
        permission: String,
        is_private: bool,
        target: PendingPermissionTarget,
        deferral: ICoreWebView2Deferral,
    }

    // SAFETY: PendingPermission COM pointers belong to the WebView2 UI STA thread and are
    // stored in a global Mutex registry resolved/cancelled from the main UI event loop.
    unsafe impl Send for PendingPermission {}

    #[derive(Clone)]
    struct TabEventContext {
        tab_id: String,
        proxy: EventLoopProxy<UserEvent>,
    }

    static PENDING_PERMISSIONS: OnceLock<Mutex<HashMap<String, PendingPermission>>> =
        OnceLock::new();
    static TAB_EVENT_CONTEXTS: OnceLock<Mutex<HashMap<usize, TabEventContext>>> = OnceLock::new();

    fn pending_registry() -> &'static Mutex<HashMap<String, PendingPermission>> {
        PENDING_PERMISSIONS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn tab_context_registry() -> &'static Mutex<HashMap<usize, TabEventContext>> {
        TAB_EVENT_CONTEXTS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Associates a WebView2 `ICoreWebView2` raw pointer with its `(tab_id, proxy)` so
    /// `attach_permission_handler` can emit interactive `PermissionPromptRequested` events
    /// without changing its public 3-argument signature.
    pub(in crate::webview2_hooks) fn register_tab_context(
        core_ptr: usize,
        tab_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        if let Ok(mut map) = tab_context_registry().lock() {
            map.insert(core_ptr, TabEventContext { tab_id, proxy });
        }
    }

    pub(in crate::webview2_hooks) fn unregister_tab_context(tab_id: &str) {
        if let Ok(mut map) = tab_context_registry().lock() {
            map.retain(|_, ctx| ctx.tab_id != tab_id);
        }
    }

    /// Resolves a deferred `PermissionRequested` prompt by `request_id` (`allow == true` -> Allow,
    /// `allow == false` -> Deny) and completes its COM deferral. Returns authoritative
    /// `ResolvedPermissionInfo` or `None` if `request_id` is invalid/expired.
    pub fn resolve_pending_permission(
        request_id: &str,
        allow: bool,
    ) -> Option<super::ResolvedPermissionInfo> {
        let entry = pending_registry()
            .lock()
            .ok()
            .and_then(|mut map| map.remove(request_id))?;
        let info = super::ResolvedPermissionInfo {
            origin: entry.origin,
            permission: entry.permission,
            is_private: entry.is_private,
        };
        // SAFETY: `entry` holds live WebView2 permission/external-URI deferral COM objects
        // resolved on the UI STA thread that created them.
        unsafe {
            match entry.target {
                PendingPermissionTarget::Permission(args) => {
                    let state = if allow {
                        COREWEBVIEW2_PERMISSION_STATE_ALLOW
                    } else {
                        COREWEBVIEW2_PERMISSION_STATE_DENY
                    };
                    let _ = args.SetState(state);
                }
                PendingPermissionTarget::ExternalUri(args) => {
                    let _ = args.SetCancel(!allow);
                }
            }
            let _ = entry.deferral.Complete();
        }
        Some(info)
    }

    /// Denies and completes all pending permission deferrals belonging to `tab_id` (e.g. on tab close).
    pub fn cancel_pending_permissions_for_tab(tab_id: &str) {
        let cancelled: Vec<PendingPermission> = pending_registry()
            .lock()
            .ok()
            .map(|mut map| {
                let matching_ids: Vec<String> = map
                    .iter()
                    .filter(|(_, entry)| entry.tab_id == tab_id)
                    .map(|(id, _)| id.clone())
                    .collect();
                matching_ids
                    .into_iter()
                    .filter_map(|id| map.remove(&id))
                    .collect()
            })
            .unwrap_or_default();

        for entry in cancelled {
            // SAFETY: Denies and completes deferred WebView2 permission objects on the UI STA thread.
            unsafe {
                match entry.target {
                    PendingPermissionTarget::Permission(args) => {
                        let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                    }
                    PendingPermissionTarget::ExternalUri(args) => {
                        let _ = args.SetCancel(true);
                    }
                }
                let _ = entry.deferral.Complete();
            }
        }
    }

    pub(in crate::webview2_hooks) fn permission_kind_to_str(
        kind: COREWEBVIEW2_PERMISSION_KIND,
    ) -> (&'static str, bool) {
        // Returns (canonical_name, is_sensitive_in_private)
        if kind == COREWEBVIEW2_PERMISSION_KIND_CAMERA {
            ("camera", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE {
            ("microphone", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION {
            ("geolocation", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS {
            ("notifications", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ {
            ("clipboard-read", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS {
            ("sensors", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY {
            ("media", false)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS {
            ("local-fonts", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE {
            ("file-read-write", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES {
            ("midi", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS {
            ("multiple-downloads", true)
        } else if kind == COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT {
            ("window-management", true)
        } else {
            ("other", true)
        }
    }

    /// Hooks `ICoreWebView2::add_PermissionRequested` and `ICoreWebView2_18::add_LaunchingExternalUriScheme`
    /// for real per-origin permissions management, deferring `"ask"` prompts to the Chrome UI.
    pub fn attach_permission_handler<W: AsWebViewRef + ?Sized>(
        webview: &W,
        permissions_store: PermissionsStore,
        is_private: bool,
    ) {
        // SAFETY: Registers WebView2 permission and external-URI COM event handlers on the UI
        // STA thread owning `webview`'s live `ICoreWebView2`.
        unsafe {
            let Some(core) = webview.wv_core() else {
                return;
            };
            let core_ptr = core.as_raw() as usize;
            let tab_ctx = tab_context_registry()
                .lock()
                .ok()
                .and_then(|map| map.get(&core_ptr).cloned());

            let tab_ctx_ext = tab_ctx.clone();
            let tab_ctx_nav = tab_ctx.clone();
            let perms_req = permissions_store.clone();
            let handler =
                PermissionRequestedEventHandler::create(Box::new(move |_sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut uri_raw = PWSTR::null();
                    let uri = if args.Uri(&mut uri_raw).is_ok() {
                        take_pwstr(uri_raw)
                    } else {
                        String::new()
                    };
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND_CAMERA;
                    let _ = args.PermissionKind(&mut kind);
                    let (perm_name, sensitive_in_private) = permission_kind_to_str(kind);

                    let Some(origin) = super::canonical_permission_origin(&uri) else {
                        let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                        return Ok(());
                    };

                    let decision = if is_private {
                        super::resolve_permission_decision(
                            &HashMap::new(),
                            &origin,
                            perm_name,
                            sensitive_in_private,
                            true,
                        )
                    } else {
                        perms_req.lock().ok().and_then(|map| {
                            super::resolve_permission_decision(
                                &map,
                                &origin,
                                perm_name,
                                sensitive_in_private,
                                false,
                            )
                        })
                    };

                    match decision.as_deref() {
                        Some("allow") => {
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
                        }
                        Some("deny") => {
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                        }
                        _ => {
                            if let Some(ref ctx) = tab_ctx {
                                if let Ok(deferral) = args.GetDeferral() {
                                    let request_id = uuid::Uuid::new_v4().to_string();
                                    let inserted = pending_registry()
                                        .lock()
                                        .map(|mut map| {
                                            map.insert(
                                                request_id.clone(),
                                                PendingPermission {
                                                    tab_id: ctx.tab_id.clone(),
                                                    origin: origin.clone(),
                                                    permission: perm_name.to_string(),
                                                    is_private,
                                                    target: PendingPermissionTarget::Permission(
                                                        args.clone(),
                                                    ),
                                                    deferral,
                                                },
                                            );
                                            true
                                        })
                                        .unwrap_or(false);
                                    if inserted {
                                        if ctx
                                            .proxy
                                            .send_event(UserEvent::PermissionPromptRequested {
                                                request_id: request_id.clone(),
                                                tab_id: ctx.tab_id.clone(),
                                                origin,
                                                permission: perm_name.to_string(),
                                            })
                                            .is_err()
                                        {
                                            let _ = resolve_pending_permission(&request_id, false);
                                        }
                                        return Ok(());
                                    }
                                }
                            }
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DEFAULT);
                        }
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            let _ = core.add_PermissionRequested(&handler, &mut token);

            if let Ok(core18) = core.cast::<ICoreWebView2_18>() {
                let perms_ext = permissions_store;
                let ext_handler = LaunchingExternalUriSchemeEventHandler::create(Box::new(
                    move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut init_raw = PWSTR::null();
                        let initiating = if args.InitiatingOrigin(&mut init_raw).is_ok() {
                            take_pwstr(init_raw)
                        } else {
                            String::new()
                        };
                        let mut uri_raw = PWSTR::null();
                        let uri = if args.Uri(&mut uri_raw).is_ok() {
                            take_pwstr(uri_raw)
                        } else {
                            String::new()
                        };
                        let action = perms_ext
                            .lock()
                            .ok()
                            .map(|map| {
                                super::resolve_external_uri_action(
                                    &map,
                                    is_private,
                                    &initiating,
                                    &uri,
                                )
                            })
                            .unwrap_or(super::ExternalUriAction::Deny);
                        match action {
                            super::ExternalUriAction::Allow => {
                                let _ = args.SetCancel(false);
                            }
                            super::ExternalUriAction::Deny => {
                                let _ = args.SetCancel(true);
                            }
                            super::ExternalUriAction::Prompt(origin) => {
                                // Cancel by default until the user explicitly approves via Aether's prompt.
                                let _ = args.SetCancel(true);
                                if let Some(ref ctx) = tab_ctx_ext {
                                    if let Ok(deferral) = args.GetDeferral() {
                                        let request_id = uuid::Uuid::new_v4().to_string();
                                        let inserted = pending_registry()
                                            .lock()
                                            .map(|mut map| {
                                                map.insert(
                                                    request_id.clone(),
                                                    PendingPermission {
                                                        tab_id: ctx.tab_id.clone(),
                                                        origin: origin.clone(),
                                                        permission: "openExternal".to_string(),
                                                        is_private,
                                                        target:
                                                            PendingPermissionTarget::ExternalUri(
                                                                args.clone(),
                                                            ),
                                                        deferral,
                                                    },
                                                );
                                                true
                                            })
                                            .unwrap_or(false);
                                        if inserted
                                            && ctx
                                                .proxy
                                                .send_event(UserEvent::PermissionPromptRequested {
                                                    request_id: request_id.clone(),
                                                    tab_id: ctx.tab_id.clone(),
                                                    origin,
                                                    permission: "openExternal".to_string(),
                                                })
                                                .is_err()
                                        {
                                            let _ = resolve_pending_permission(&request_id, false);
                                        }
                                    }
                                }
                            }
                        }
                        Ok(())
                    },
                ));
                let mut ext_token = 0i64;
                let _ = core18.add_LaunchingExternalUriScheme(&ext_handler, &mut ext_token);
            }

            if let Some(ctx) = tab_ctx_nav {
                let nav_tab_id = ctx.tab_id;
                let nav_perm_cancel =
                    NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
                        if let Some(args) = args {
                            let mut uri_raw = PWSTR::null();
                            if args.Uri(&mut uri_raw).is_ok() {
                                let uri = take_pwstr(uri_raw);
                                if !uri.is_empty() && !uri.eq_ignore_ascii_case("about:blank") {
                                    cancel_pending_permissions_for_tab(&nav_tab_id);
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut nav_tok = 0i64;
                let _ = core.add_NavigationStarting(&nav_perm_cancel, &mut nav_tok);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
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
}

#[cfg(all(target_os = "windows", test))]
pub(in crate::webview2_hooks) use imp::permission_kind_to_str;
pub use imp::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
};
#[cfg(target_os = "windows")]
pub(in crate::webview2_hooks) use imp::{register_tab_context, unregister_tab_context};

#[cfg(test)]
mod tests {
    use super::{
        canonical_permission_origin, is_blocked_external_scheme, resolve_permission_decision,
    };
    use std::collections::HashMap;

    #[test]
    fn private_tabs_never_inherit_persistent_allow_permissions() {
        let mut store = HashMap::new();
        store.insert(
            ("https://example.com".to_string(), "camera".to_string()),
            "allow".to_string(),
        );
        store.insert(
            ("https://example.com".to_string(), "media".to_string()),
            "allow".to_string(),
        );
        store.insert(
            ("https://example.com".to_string(), "autoplay".to_string()),
            "allow".to_string(),
        );
        store.insert(
            ("https://example.com".to_string(), "other".to_string()),
            "allow".to_string(),
        );

        assert_eq!(
            resolve_permission_decision(&store, "https://example.com", "camera", true, true)
                .as_deref(),
            Some("deny")
        );
        assert_eq!(
            resolve_permission_decision(&store, "https://example.com", "media", false, true),
            None
        );
        assert_eq!(
            resolve_permission_decision(&store, "https://example.com", "other", false, true),
            None
        );
        assert_eq!(
            resolve_permission_decision(&store, "https://example.com", "other", true, true)
                .as_deref(),
            Some("deny")
        );

        assert_eq!(
            resolve_permission_decision(&store, "https://example.com", "camera", true, false)
                .as_deref(),
            Some("allow")
        );
        assert_eq!(
            resolve_permission_decision(&store, "https://example.com", "media", false, false)
                .as_deref(),
            Some("allow")
        );
    }

    #[test]
    fn canonical_origin_and_external_scheme_block_opaque_null_and_dangerous_uris() {
        assert_eq!(
            canonical_permission_origin("https://Example.COM:8443/path"),
            Some("https://example.com:8443".to_string())
        );
        assert_eq!(
            canonical_permission_origin("blob:https://example.com/1234"),
            Some("https://example.com".to_string())
        );
        assert_eq!(canonical_permission_origin("null"), None);
        assert_eq!(canonical_permission_origin("data:text/html,hi"), None);
        assert_eq!(
            canonical_permission_origin("file:///C:/Windows/win.ini"),
            None
        );
        assert_eq!(canonical_permission_origin("about:blank"), None);

        let mut store = HashMap::new();
        store.insert(("null".into(), "camera".into()), "allow".into());
        assert_eq!(
            resolve_permission_decision(&store, "null", "camera", true, false).as_deref(),
            Some("deny")
        );
        assert_eq!(
            resolve_permission_decision(&store, "data:text/html,x", "notifications", false, false)
                .as_deref(),
            Some("deny")
        );

        assert!(is_blocked_external_scheme("ms-msdt:/id"));
        assert!(is_blocked_external_scheme("search-ms:query=foo"));
        assert!(is_blocked_external_scheme("javascript:alert(1)"));
        assert!(is_blocked_external_scheme("file:///C:/Windows/notepad.exe"));
        assert!(is_blocked_external_scheme("aether://settings"));
        assert!(!is_blocked_external_scheme("mailto:user@example.com"));
        assert!(!is_blocked_external_scheme(
            "zoommtg://zoom.us/join?confno=123"
        ));
    }

    #[test]
    fn external_uri_action_never_silently_allows_unknown_or_unprompted_requests() {
        use super::{resolve_external_uri_action, ExternalUriAction};

        let mut store = HashMap::new();
        // No stored decision with valid initiating origin -> prompts (and cancels until approved)
        assert_eq!(
            resolve_external_uri_action(
                &store,
                false,
                "https://App.Example.COM/meet",
                "zoommtg://zoom.us/join?confno=123"
            ),
            ExternalUriAction::Prompt("https://app.example.com".to_string())
        );

        // Missing initiating origin + non-http external URI -> denied by default (no silent allow)
        assert_eq!(
            resolve_external_uri_action(&store, false, "", "mailto:user@example.com"),
            ExternalUriAction::Deny
        );

        // Private tabs and dangerous schemes -> always denied
        store.insert(
            (
                "https://app.example.com".to_string(),
                "openExternal".to_string(),
            ),
            "allow".to_string(),
        );
        assert_eq!(
            resolve_external_uri_action(
                &store,
                true,
                "https://app.example.com",
                "zoommtg://zoom.us/join"
            ),
            ExternalUriAction::Deny
        );
        assert_eq!(
            resolve_external_uri_action(&store, false, "https://app.example.com", "ms-msdt:/id"),
            ExternalUriAction::Deny
        );
        assert_eq!(
            resolve_external_uri_action(
                &store,
                false,
                "https://app.example.com",
                "zoommtg://zoom.us/join"
            ),
            ExternalUriAction::Allow
        );

        store.insert(
            (
                "https://app.example.com".to_string(),
                "openExternal".to_string(),
            ),
            "deny".to_string(),
        );
        assert_eq!(
            resolve_external_uri_action(
                &store,
                false,
                "https://app.example.com",
                "zoommtg://zoom.us/join"
            ),
            ExternalUriAction::Deny
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn unknown_webview2_permission_kind_defaults_to_sensitive_other() {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
            COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION,
        };

        assert_eq!(
            super::imp::permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION),
            ("other", true)
        );
        assert_eq!(
            super::imp::permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND(9999)),
            ("other", true)
        );
        assert_eq!(
            super::imp::permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY),
            ("media", false)
        );
    }
}
