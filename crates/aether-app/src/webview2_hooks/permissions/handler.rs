use super::super::AsWebViewRef;
use super::policy::{
    apply_top_frame_origin_guard, can_enqueue_pending_permission, canonical_permission_origin,
    extract_valid_external_scheme, is_launchable_external_protocol_uri,
    open_external_permission_key, resolve_external_uri_action_with_gesture,
    resolve_permission_decision, ExternalUriAction, PermissionsStore, ResolvedPermissionInfo,
};
use super::protocol::{launch_external_uri_safely, lookup_registered_protocol_app};
use crate::events::UserEvent;
use std::collections::{HashMap, HashSet};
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
    COREWEBVIEW2_PERMISSION_STATE_DENY,
};
use webview2_com::{
    take_pwstr, LaunchingExternalUriSchemeEventHandler, NavigationStartingEventHandler,
    PermissionRequestedEventHandler,
};
use windows::core::{Interface, PWSTR};

enum PendingPermissionTarget {
    Permission(ICoreWebView2PermissionRequestedEventArgs),
    ExternalUriLaunch { uri: String },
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

static PENDING_PERMISSIONS: OnceLock<Mutex<HashMap<String, PendingPermission>>> = OnceLock::new();
static TAB_EVENT_CONTEXTS: OnceLock<Mutex<HashMap<usize, TabEventContext>>> = OnceLock::new();
static EXTERNAL_URI_INTERCEPTOR_TABS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn pending_registry() -> &'static Mutex<HashMap<String, PendingPermission>> {
    PENDING_PERMISSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn tab_context_registry() -> &'static Mutex<HashMap<usize, TabEventContext>> {
    TAB_EVENT_CONTEXTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn external_uri_interceptor_registry() -> &'static Mutex<HashSet<String>> {
    EXTERNAL_URI_INTERCEPTOR_TABS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn set_external_uri_interceptor_active(tab_id: &str, active: bool) {
    if let Ok(mut set) = external_uri_interceptor_registry().lock() {
        if active {
            set.insert(tab_id.to_string());
        } else {
            set.remove(tab_id);
        }
    }
}

/// Returns `true` only when `ICoreWebView2_18::add_LaunchingExternalUriScheme` was
/// successfully registered for `tab_id`; fails closed (`false`) otherwise.
pub(in crate::webview2_hooks) fn is_external_uri_interceptor_active(tab_id: &str) -> bool {
    external_uri_interceptor_registry()
        .lock()
        .ok()
        .is_some_and(|set| set.contains(tab_id))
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
    set_external_uri_interceptor_active(tab_id, false);
    if let Ok(mut map) = tab_context_registry().lock() {
        map.retain(|_, ctx| ctx.tab_id != tab_id);
    }
}

fn handle_external_uri_launch(
    tab_ctx: Option<&TabEventContext>,
    perms_store: &PermissionsStore,
    is_private: bool,
    is_user_initiated: bool,
    initiating_origin: &str,
    top_frame_url: &str,
    uri: &str,
) {
    if !is_user_initiated {
        return;
    }
    let Some(scheme) = extract_valid_external_scheme(uri) else {
        return;
    };
    if !is_launchable_external_protocol_uri(uri) {
        return;
    }
    let Some(app_name) = lookup_registered_protocol_app(&scheme) else {
        return;
    };
    let action = perms_store
        .lock()
        .ok()
        .map(|map| {
            resolve_external_uri_action_with_gesture(
                &map,
                is_private,
                is_user_initiated,
                initiating_origin,
                top_frame_url,
                uri,
            )
        })
        .unwrap_or(ExternalUriAction::Deny);

    match action {
        ExternalUriAction::Allow => {
            let _ = launch_external_uri_safely(uri);
        }
        ExternalUriAction::Deny => {}
        ExternalUriAction::Prompt(origin) => {
            let Some(ctx) = tab_ctx else {
                return;
            };
            let normalized_uri = uri.trim().to_string();
            let scoped_permission = open_external_permission_key(&scheme);
            let mut should_emit = false;
            let request_id = uuid::Uuid::new_v4().to_string();
            if let Ok(mut map) = pending_registry().lock() {
                let existing: Vec<(&str, &str, &str)> = map
                    .values()
                    .map(|e| (e.tab_id.as_str(), e.origin.as_str(), e.permission.as_str()))
                    .collect();
                // Deduplicate by (tab_id, origin, openExternal:<scheme>) and cap per-tab pending
                // prompts (TOCTOU + deferral exhaustion defense).
                if can_enqueue_pending_permission(
                    &existing,
                    &ctx.tab_id,
                    &origin,
                    &scoped_permission,
                ) {
                    map.insert(
                        request_id.clone(),
                        PendingPermission {
                            tab_id: ctx.tab_id.clone(),
                            origin: origin.clone(),
                            permission: scoped_permission,
                            is_private,
                            target: PendingPermissionTarget::ExternalUriLaunch {
                                uri: normalized_uri,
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

/// Resolves a deferred `PermissionRequested` or external protocol prompt by `request_id`
/// (`allow == true` -> Allow/Launch, `allow == false` -> Deny) and completes any COM deferral.
/// Returns authoritative `ResolvedPermissionInfo` or `None` if `request_id` is invalid/expired.
pub fn resolve_pending_permission(request_id: &str, allow: bool) -> Option<ResolvedPermissionInfo> {
    let entry = pending_registry()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(request_id))?;
    let info = ResolvedPermissionInfo {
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
        let handler = PermissionRequestedEventHandler::create(Box::new(move |sender, args| {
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

            let Some(origin) = canonical_permission_origin(&uri) else {
                let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                return Ok(());
            };

            let sender_source = sender
                .and_then(|s| {
                    let mut src_raw = PWSTR::null();
                    s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                })
                .unwrap_or_default();
            let top_frame_url = if canonical_permission_origin(&sender_source).is_some() {
                sender_source
            } else {
                tab_ctx
                    .as_ref()
                    .and_then(|c| c.current_top_url.lock().ok().map(|s| s.clone()))
                    .unwrap_or_default()
            };

            let raw_decision = if is_private {
                resolve_permission_decision(
                    &HashMap::new(),
                    &origin,
                    perm_name,
                    sensitive_in_private,
                    true,
                )
            } else {
                perms_req.lock().ok().and_then(|map| {
                    resolve_permission_decision(
                        &map,
                        &origin,
                        perm_name,
                        sensitive_in_private,
                        false,
                    )
                })
            };
            let decision = apply_top_frame_origin_guard(
                raw_decision,
                sensitive_in_private,
                &origin,
                &top_frame_url,
            );

            match decision.as_deref() {
                Some("allow") => {
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
                }
                Some("deny") => {
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                }
                _ => {
                    if let Some(ref ctx) = tab_ctx {
                        let can_enqueue = pending_registry()
                            .lock()
                            .map(|map| {
                                let existing: Vec<(&str, &str, &str)> = map
                                    .values()
                                    .map(|e| {
                                        (
                                            e.tab_id.as_str(),
                                            e.origin.as_str(),
                                            e.permission.as_str(),
                                        )
                                    })
                                    .collect();
                                can_enqueue_pending_permission(
                                    &existing,
                                    &ctx.tab_id,
                                    &origin,
                                    perm_name,
                                )
                            })
                            .unwrap_or(false);
                        if !can_enqueue {
                            // Deduplicate (tab_id, origin, permission) and cap per-tab deferrals
                            // to prevent COM deferral exhaustion by hostile pages.
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                            return Ok(());
                        }
                        if let Ok(deferral) = args.GetDeferral() {
                            let request_id = uuid::Uuid::new_v4().to_string();
                            let inserted = pending_registry()
                                .lock()
                                .map(|mut map| {
                                    let existing: Vec<(&str, &str, &str)> = map
                                        .values()
                                        .map(|e| {
                                            (
                                                e.tab_id.as_str(),
                                                e.origin.as_str(),
                                                e.permission.as_str(),
                                            )
                                        })
                                        .collect();
                                    if !can_enqueue_pending_permission(
                                        &existing,
                                        &ctx.tab_id,
                                        &origin,
                                        perm_name,
                                    ) {
                                        return false;
                                    }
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
                                            deferral: Some(deferral.clone()),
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
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                            let _ = deferral.Complete();
                            return Ok(());
                        }
                    }
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = core.add_PermissionRequested(&handler, &mut token);

        if let Some(ref ctx) = tab_ctx_ext {
            set_external_uri_interceptor_active(&ctx.tab_id, false);
        }
        let mut ext_interceptor_registered = false;
        if let Ok(core18) = core.cast::<ICoreWebView2_18>() {
            let perms_ext = permissions_store;
            let tab_ctx_ext_cb = tab_ctx_ext.clone();
            let ext_handler =
                LaunchingExternalUriSchemeEventHandler::create(Box::new(move |sender, args| {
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
                    let top_frame_url = if canonical_permission_origin(&sender_source).is_some() {
                        sender_source
                    } else {
                        tab_ctx_ext_cb
                            .as_ref()
                            .and_then(|c| c.current_top_url.lock().ok().map(|s| s.clone()))
                            .unwrap_or_default()
                    };
                    let mut user_initiated = windows::core::BOOL(0);
                    let _ = args.IsUserInitiated(&mut user_initiated);
                    let is_user_initiated = user_initiated.as_bool();
                    handle_external_uri_launch(
                        tab_ctx_ext_cb.as_ref(),
                        &perms_ext,
                        is_private,
                        is_user_initiated,
                        &initiating,
                        &top_frame_url,
                        &uri,
                    );
                    Ok(())
                }));
            let mut ext_token = 0i64;
            if core18
                .add_LaunchingExternalUriScheme(&ext_handler, &mut ext_token)
                .is_ok()
            {
                ext_interceptor_registered = true;
            }
        }
        if let Some(ref ctx) = tab_ctx_ext {
            if ext_interceptor_registered {
                set_external_uri_interceptor_active(&ctx.tab_id, true);
            } else {
                eprintln!(
                    "[aether-webview2] ICoreWebView2_18 LaunchingExternalUriScheme unavailable; external URI schemes will fail closed"
                );
            }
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
                                && !is_launchable_external_protocol_uri(&uri)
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
