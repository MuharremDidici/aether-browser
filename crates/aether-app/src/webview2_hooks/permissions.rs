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

pub(crate) const MAX_EXTERNAL_URI_LEN: usize = 32_768;

/// Extracts and validates an external URI scheme (`RFC 3986` syntax, `<= 64` chars,
/// no ASCII control chars, total URI length `<= MAX_EXTERNAL_URI_LEN`).
pub(crate) fn extract_valid_external_scheme(raw_uri: &str) -> Option<String> {
    let trimmed = raw_uri.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_EXTERNAL_URI_LEN
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let bytes = scheme.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    if !bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    Some(scheme)
}

/// Rejects external protocol URIs that expose local script execution, arbitrary file open,
/// browser-internal schemes, or known Windows OS handler abuse paths.
pub(crate) fn is_blocked_external_scheme(raw_uri: &str) -> bool {
    let Some(scheme) = extract_valid_external_scheme(raw_uri) else {
        return true;
    };
    matches!(
        scheme.as_str(),
        "javascript"
            | "vbscript"
            | "jscript"
            | "data"
            | "file"
            | "blob"
            | "about"
            | "view-source"
            | "aether"
            | "aether-chrome"
            | "chrome"
            | "edge"
            | "devtools"
            | "chrome-extension"
            | "extension"
            | "filesystem"
            | "ms-msdt"
            | "search-ms"
            | "search"
            | "ms-appinstaller"
            | "ms-cxh"
            | "ms-cxh-full"
            | "shell"
            | "smb"
            | "hcp"
            | "mhtml"
            | "its"
            | "mk"
            | "res"
            | "afp"
    )
}

/// Returns `true` when `raw_uri` is a syntactically valid, non-web, non-blocked external
/// protocol URI (such as `sslauncher://`, `zoommtg://`, `msteams://`, `mailto:`).
pub(crate) fn is_launchable_external_protocol_uri(raw_uri: &str) -> bool {
    let Some(scheme) = extract_valid_external_scheme(raw_uri) else {
        return false;
    };
    if matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp") {
        return false;
    }
    !is_blocked_external_scheme(raw_uri)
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
#[cfg(test)]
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

/// Evaluates whether an external URI scheme launch should be allowed, denied, or prompted,
/// falling back to `tab_top_url` when `initiating_origin` is empty, `about:blank`, or opaque `"null"`.
/// An opaque `"null"` initiating origin NEVER silently inherits a persisted `"allow"` grant.
pub(crate) fn resolve_external_uri_action_with_fallback(
    permissions: &HashMap<(String, String), String>,
    is_private: bool,
    initiating_origin: &str,
    tab_top_url: &str,
    uri: &str,
) -> ExternalUriAction {
    if is_private || !is_launchable_external_protocol_uri(uri) {
        return ExternalUriAction::Deny;
    }
    let init_trimmed = initiating_origin.trim();
    let (origin, from_opaque) = if !init_trimmed.is_empty()
        && !init_trimmed.eq_ignore_ascii_case("about:blank")
        && !init_trimmed.eq_ignore_ascii_case("null")
    {
        let Some(canon) = canonical_permission_origin(init_trimmed) else {
            return ExternalUriAction::Deny;
        };
        (canon, false)
    } else {
        let Some(canon) = canonical_permission_origin(tab_top_url) else {
            return ExternalUriAction::Deny;
        };
        (canon, init_trimmed.eq_ignore_ascii_case("null"))
    };

    match permissions
        .get(&(origin.clone(), "openExternal".to_string()))
        .map(String::as_str)
    {
        Some("deny") => ExternalUriAction::Deny,
        Some("allow") if !from_opaque => ExternalUriAction::Allow,
        _ => ExternalUriAction::Prompt(origin),
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::super::AsWebViewRef;
    use super::PermissionsStore;
    use crate::events::UserEvent;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    use tao::event_loop::EventLoopProxy;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Deferral, ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2_18,
        COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
        COREWEBVIEW2_PERMISSION_KIND_CAMERA, COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
        COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE, COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
        COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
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
    use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT, KEY_READ,
        REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Shell::{
        AssocQueryStringW, ShellExecuteW, ASSOCF_IS_PROTOCOL, ASSOCSTR, ASSOCSTR_EXECUTABLE,
        ASSOCSTR_FRIENDLYAPPNAME,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    enum PendingPermissionTarget {
        Permission(ICoreWebView2PermissionRequestedEventArgs),
        ExternalUriLaunch { uri: String, scheme: String },
    }

    struct PendingPermission {
        tab_id: String,
        origin: String,
        permission: String,
        is_private: bool,
        target: PendingPermissionTarget,
        deferral: Option<ICoreWebView2Deferral>,
    }

    // SAFETY: PendingPermission COM pointers belong to the WebView2 UI STA thread and are
    // stored in a global Mutex registry resolved/cancelled from the main UI event loop.
    unsafe impl Send for PendingPermission {}

    #[derive(Clone)]
    struct TabEventContext {
        tab_id: String,
        proxy: EventLoopProxy<UserEvent>,
        current_top_url: Arc<Mutex<String>>,
        permissions_store: Option<PermissionsStore>,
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

    fn is_valid_scheme_token(scheme: &str) -> bool {
        let bytes = scheme.as_bytes();
        !bytes.is_empty()
            && bytes.len() <= 64
            && bytes[0].is_ascii_alphabetic()
            && bytes[1..]
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    }

    /// Queries the Windows protocol handler association for `scheme`, returning the registered
    /// friendly application name (or executable stem / protocol name) when registered, or `None`.
    pub(super) fn lookup_registered_protocol_app(scheme: &str) -> Option<String> {
        if !is_valid_scheme_token(scheme) {
            return None;
        }
        let scheme_lower = scheme.to_ascii_lowercase();
        let scheme_h = HSTRING::from(scheme_lower.as_str());

        let assoc_query = |kind: ASSOCSTR| -> Option<String> {
            let mut cch = 0u32;
            let hr_len = unsafe {
                AssocQueryStringW(
                    ASSOCF_IS_PROTOCOL,
                    kind,
                    &scheme_h,
                    PCWSTR::null(),
                    None,
                    &mut cch,
                )
            };
            if !hr_len.is_ok() || !(2..=1024).contains(&cch) {
                return None;
            }
            let mut buf = vec![0u16; cch as usize];
            let hr_val = unsafe {
                AssocQueryStringW(
                    ASSOCF_IS_PROTOCOL,
                    kind,
                    &scheme_h,
                    PCWSTR::null(),
                    Some(PWSTR(buf.as_mut_ptr())),
                    &mut cch,
                )
            };
            if !hr_val.is_ok() {
                return None;
            }
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let decoded = String::from_utf16_lossy(&buf[..end]).trim().to_string();
            (!decoded.is_empty()).then_some(decoded)
        };

        if let Some(friendly) = assoc_query(ASSOCSTR_FRIENDLYAPPNAME) {
            return Some(friendly);
        }
        if let Some(exe_path) = assoc_query(ASSOCSTR_EXECUTABLE) {
            let stem = std::path::Path::new(&exe_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            return Some(stem.unwrap_or(scheme_lower));
        }

        // Registry fallback: HKEY_CLASSES_ROOT\<scheme> must contain "URL Protocol"
        let mut hkey = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &scheme_h, Some(0), KEY_READ, &mut hkey) }
            .is_err()
        {
            return None;
        }
        let mut cb = 0u32;
        let has_url_protocol =
            unsafe { RegQueryValueExW(hkey, w!("URL Protocol"), None, None, None, Some(&mut cb)) }
                .is_ok();
        if !has_url_protocol {
            let _ = unsafe { RegCloseKey(hkey) };
            return None;
        }

        let mut val_type = REG_VALUE_TYPE(0);
        let mut byte_len = 0u32;
        let mut resolved_name = None;
        if unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR::null(),
                None,
                Some(&mut val_type),
                None,
                Some(&mut byte_len),
            )
        }
        .is_ok()
            && (val_type == REG_SZ || val_type == REG_EXPAND_SZ)
            && (2..=2048).contains(&byte_len)
        {
            let mut bytes = vec![0u8; byte_len as usize];
            if unsafe {
                RegQueryValueExW(
                    hkey,
                    PCWSTR::null(),
                    None,
                    Some(&mut val_type),
                    Some(bytes.as_mut_ptr()),
                    Some(&mut byte_len),
                )
            }
            .is_ok()
            {
                let u16_slice: Vec<u16> = bytes[..byte_len as usize]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let end = u16_slice
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(u16_slice.len());
                let raw_desc = String::from_utf16_lossy(&u16_slice[..end]);
                let trimmed = raw_desc.trim();
                let stripped = if trimmed
                    .get(..4)
                    .is_some_and(|p| p.eq_ignore_ascii_case("url:"))
                {
                    trimmed[4..].trim()
                } else {
                    trimmed
                };
                if !stripped.is_empty() {
                    resolved_name = Some(stripped.to_string());
                }
            }
        }
        let _ = unsafe { RegCloseKey(hkey) };
        Some(resolved_name.unwrap_or(scheme_lower))
    }

    fn launch_external_uri_safely(raw_uri: &str) -> Result<(), String> {
        let trimmed = raw_uri.trim();
        if !super::is_launchable_external_protocol_uri(trimmed) {
            return Err("Blocked or invalid external protocol URI".to_string());
        }
        let uri_h = HSTRING::from(trimmed);
        let res = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &uri_h,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = res.0 as isize;
        if code > 32 {
            Ok(())
        } else {
            Err(format!("ShellExecuteW failed with code {code}"))
        }
    }

    /// Associates a WebView2 `ICoreWebView2` raw pointer with its `(tab_id, proxy, current_top_url)`
    /// so `attach_permission_handler` can emit interactive `PermissionPromptRequested` events
    /// without changing its public 3-argument signature.
    pub(in crate::webview2_hooks) fn register_tab_context(
        core_ptr: usize,
        tab_id: String,
        proxy: EventLoopProxy<UserEvent>,
        current_top_url: Arc<Mutex<String>>,
    ) {
        if let Ok(mut map) = tab_context_registry().lock() {
            map.insert(
                core_ptr,
                TabEventContext {
                    tab_id,
                    proxy,
                    current_top_url,
                    permissions_store: None,
                },
            );
        }
    }

    pub(in crate::webview2_hooks) fn unregister_tab_context(tab_id: &str) {
        if let Ok(mut map) = tab_context_registry().lock() {
            map.retain(|_, ctx| ctx.tab_id != tab_id);
        }
    }

    fn handle_external_uri_launch(
        tab_ctx: Option<&TabEventContext>,
        perms_store: &PermissionsStore,
        is_private: bool,
        initiating_origin: &str,
        fallback_source_url: &str,
        uri: &str,
    ) {
        let Some(scheme) = super::extract_valid_external_scheme(uri) else {
            return;
        };
        if !super::is_launchable_external_protocol_uri(uri) {
            return;
        }
        let Some(app_name) = lookup_registered_protocol_app(&scheme) else {
            return;
        };
        let effective_fallback =
            if super::canonical_permission_origin(fallback_source_url).is_some() {
                fallback_source_url.to_string()
            } else {
                tab_ctx
                    .and_then(|c| c.current_top_url.lock().ok().map(|s| s.clone()))
                    .unwrap_or_default()
            };
        let action = perms_store
            .lock()
            .ok()
            .map(|map| {
                super::resolve_external_uri_action_with_fallback(
                    &map,
                    is_private,
                    initiating_origin,
                    &effective_fallback,
                    uri,
                )
            })
            .unwrap_or(super::ExternalUriAction::Deny);

        match action {
            super::ExternalUriAction::Allow => {
                let _ = launch_external_uri_safely(uri);
            }
            super::ExternalUriAction::Deny => {}
            super::ExternalUriAction::Prompt(origin) => {
                let Some(ctx) = tab_ctx else {
                    return;
                };
                let normalized_uri = uri.trim().to_string();
                let mut should_emit = false;
                let request_id = uuid::Uuid::new_v4().to_string();
                if let Ok(mut map) = pending_registry().lock() {
                    let existing = map.values_mut().find(|entry| {
                        entry.tab_id == ctx.tab_id
                            && entry.origin == origin
                            && matches!(
                                &entry.target,
                                PendingPermissionTarget::ExternalUriLaunch {
                                    scheme: existing_scheme,
                                    ..
                                } if existing_scheme == &scheme
                            )
                    });
                    if let Some(entry) = existing {
                        if let PendingPermissionTarget::ExternalUriLaunch {
                            uri: ref mut stored_uri,
                            ..
                        } = entry.target
                        {
                            *stored_uri = normalized_uri;
                        }
                    } else {
                        map.insert(
                            request_id.clone(),
                            PendingPermission {
                                tab_id: ctx.tab_id.clone(),
                                origin: origin.clone(),
                                permission: "openExternal".to_string(),
                                is_private,
                                target: PendingPermissionTarget::ExternalUriLaunch {
                                    uri: normalized_uri,
                                    scheme: scheme.clone(),
                                },
                                deferral: None,
                            },
                        );
                        should_emit = true;
                    }
                }
                if should_emit
                    && ctx
                        .proxy
                        .send_event(UserEvent::PermissionPromptRequested {
                            request_id: request_id.clone(),
                            tab_id: ctx.tab_id.clone(),
                            origin,
                            permission: "openExternal".to_string(),
                            protocol_scheme: Some(scheme),
                            target_app_name: Some(app_name),
                        })
                        .is_err()
                {
                    let _ = resolve_pending_permission(&request_id, false);
                }
            }
        }
    }

    pub(in crate::webview2_hooks) fn handle_external_uri_from_new_window(
        core_ptr: usize,
        fallback_source_url: &str,
        raw_uri: &str,
        is_private: bool,
    ) {
        let tab_ctx = tab_context_registry()
            .lock()
            .ok()
            .and_then(|map| map.get(&core_ptr).cloned());
        if let Some(ref ctx) = tab_ctx {
            if let Some(ref perms_store) = ctx.permissions_store {
                handle_external_uri_launch(
                    Some(ctx),
                    perms_store,
                    is_private,
                    fallback_source_url,
                    fallback_source_url,
                    raw_uri,
                );
            }
        }
    }

    /// Resolves a deferred `PermissionRequested` or external protocol prompt by `request_id`
    /// (`allow == true` -> Allow/Launch, `allow == false` -> Deny) and completes any COM deferral.
    /// Returns authoritative `ResolvedPermissionInfo` or `None` if `request_id` is invalid/expired.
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
                PendingPermissionTarget::ExternalUriLaunch { uri, .. } => {
                    if allow {
                        let _ = launch_external_uri_safely(&uri);
                    }
                }
            }
            if let Some(deferral) = entry.deferral {
                let _ = deferral.Complete();
            }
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
                    PendingPermissionTarget::ExternalUriLaunch { .. } => {}
                }
                if let Some(deferral) = entry.deferral {
                    let _ = deferral.Complete();
                }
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
            let tab_ctx = tab_context_registry().lock().ok().and_then(|mut map| {
                if let Some(ctx) = map.get_mut(&core_ptr) {
                    ctx.permissions_store = Some(permissions_store.clone());
                    Some(ctx.clone())
                } else {
                    None
                }
            });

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
                                                    deferral: Some(deferral),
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
                                                protocol_scheme: None,
                                                target_app_name: None,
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
                    move |sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        // Always suppress WebView2's built-in modal dialog and never hang a COM
                        // deferral on the navigation pipeline; approved launches invoke ShellExecuteW.
                        let _ = args.SetCancel(true);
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
                        let sender_source = sender
                            .and_then(|s| {
                                let mut src_raw = PWSTR::null();
                                s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                            })
                            .unwrap_or_default();
                        handle_external_uri_launch(
                            tab_ctx_ext.as_ref(),
                            &perms_ext,
                            is_private,
                            &initiating,
                            &sender_source,
                            &uri,
                        );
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
                                if !uri.is_empty()
                                    && !uri.eq_ignore_ascii_case("about:blank")
                                    && !super::is_launchable_external_protocol_uri(&uri)
                                {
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
pub(in crate::webview2_hooks) use imp::{
    handle_external_uri_from_new_window, register_tab_context, unregister_tab_context,
};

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

    #[test]
    fn launchable_external_protocol_uri_accepts_custom_schemes_and_rejects_web_or_dangerous() {
        use super::{is_launchable_external_protocol_uri, MAX_EXTERNAL_URI_LEN};

        assert!(is_launchable_external_protocol_uri(
            "sslauncher://launch?token=abc"
        ));
        assert!(is_launchable_external_protocol_uri(
            "thycotic.secretserver://open"
        ));
        assert!(is_launchable_external_protocol_uri(
            "zoommtg://zoom.us/join?confno=123"
        ));
        assert!(is_launchable_external_protocol_uri("mailto:a@b.com"));
        assert!(is_launchable_external_protocol_uri(
            "msteams://l/meetup-join"
        ));
        assert!(is_launchable_external_protocol_uri(
            "ms-word:ofe|u|https://example.com/doc.docx"
        ));

        assert!(!is_launchable_external_protocol_uri("https://example.com"));
        assert!(!is_launchable_external_protocol_uri(
            "http://localhost:8080"
        ));
        assert!(!is_launchable_external_protocol_uri("ws://localhost:8080"));
        assert!(!is_launchable_external_protocol_uri("wss://example.com"));
        assert!(!is_launchable_external_protocol_uri("ftp://example.com"));
        assert!(!is_launchable_external_protocol_uri(
            "file:///C:/Windows/win.ini"
        ));
        assert!(!is_launchable_external_protocol_uri("javascript:alert(1)"));
        assert!(!is_launchable_external_protocol_uri("ms-msdt:/id"));
        assert!(!is_launchable_external_protocol_uri("search-ms:q=1"));
        assert!(!is_launchable_external_protocol_uri("search:query=1"));
        assert!(!is_launchable_external_protocol_uri(
            "aether-chrome://localhost/index.html"
        ));
        assert!(!is_launchable_external_protocol_uri("aether://settings"));
        assert!(!is_launchable_external_protocol_uri("chrome://settings"));
        assert!(!is_launchable_external_protocol_uri("edge://settings"));
        assert!(!is_launchable_external_protocol_uri("sslauncher://a\r\nb"));

        let oversized = format!("sslauncher://{}", "a".repeat(MAX_EXTERNAL_URI_LEN));
        assert!(!is_launchable_external_protocol_uri(&oversized));
    }

    #[test]
    fn external_uri_action_with_fallback_handles_blank_and_opaque_origins_safely() {
        use super::{resolve_external_uri_action_with_fallback, ExternalUriAction};

        let mut store = HashMap::new();
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                false,
                "",
                "https://Vault.Example.COM/secrets",
                "sslauncher://launch?token=1",
            ),
            ExternalUriAction::Prompt("https://vault.example.com".to_string())
        );
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                false,
                "about:blank",
                "https://Vault.Example.COM/secrets",
                "sslauncher://launch?token=1",
            ),
            ExternalUriAction::Prompt("https://vault.example.com".to_string())
        );

        store.insert(
            (
                "https://vault.example.com".to_string(),
                "openExternal".to_string(),
            ),
            "allow".to_string(),
        );
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                false,
                "",
                "https://vault.example.com/secrets",
                "sslauncher://launch?token=1",
            ),
            ExternalUriAction::Allow
        );
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                false,
                "about:blank",
                "https://vault.example.com/secrets",
                "sslauncher://launch?token=1",
            ),
            ExternalUriAction::Allow
        );

        // Opaque "null" origin falls back to tab_top_url ONLY as Prompt, NEVER auto-Allow
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                false,
                "null",
                "https://vault.example.com/secrets",
                "sslauncher://launch?token=1",
            ),
            ExternalUriAction::Prompt("https://vault.example.com".to_string())
        );

        // Private tabs always deny
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                true,
                "",
                "https://vault.example.com/secrets",
                "sslauncher://launch?token=1",
            ),
            ExternalUriAction::Deny
        );

        // Non-http tab_top_url denies
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                false,
                "",
                "aether://newtab",
                "sslauncher://launch?token=1",
            ),
            ExternalUriAction::Deny
        );

        store.insert(
            (
                "https://vault.example.com".to_string(),
                "openExternal".to_string(),
            ),
            "deny".to_string(),
        );
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                false,
                "",
                "https://vault.example.com/secrets",
                "sslauncher://launch?token=1",
            ),
            ExternalUriAction::Deny
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_protocol_app_lookup_detects_registered_and_rejects_unregistered_or_invalid() {
        assert!(
            ["https", "http", "mailto", "ms-settings"]
                .iter()
                .any(|scheme| super::imp::lookup_registered_protocol_app(scheme).is_some()),
            "expected at least one standard Windows protocol (https/http/mailto/ms-settings) to resolve"
        );
        assert_eq!(
            super::imp::lookup_registered_protocol_app("aether-unregistered-proto-99999"),
            None
        );
        assert_eq!(
            super::imp::lookup_registered_protocol_app("bad:scheme"),
            None
        );
        assert_eq!(super::imp::lookup_registered_protocol_app("../x"), None);
    }
}
