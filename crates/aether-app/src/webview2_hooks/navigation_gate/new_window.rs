use super::super::{accelerators, permissions, resource_filter};
use super::oauth_popups::{complete_oauth_popup, store_pending_oauth_popup};
use super::policy::{
    decide_new_window_policy, is_chrome_scheme_uri, should_open_new_window_in_background,
    should_passthrough_external_navigation, NewWindowPolicy,
};
use super::state::{take_recent_background_link_click, workspace_id_for_tab};
use crate::app_runtime::SharedShield;
use crate::events::UserEvent;
use std::sync::Arc;
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2NewWindowRequestedEventArgs,
};
use webview2_com::{take_pwstr, NewWindowRequestedEventHandler};
use windows::core::{Interface, PWSTR};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MBUTTON, VK_SHIFT};

pub(super) struct NewWindowCtx {
    pub(super) tab_id: String,
    pub(super) window_id: WindowId,
    pub(super) workspace_id: String,
    pub(super) is_private: bool,
    pub(super) shield: Arc<SharedShield>,
    pub(super) proxy: EventLoopProxy<UserEvent>,
}

/// Reads popup feature flags and optional positive dimensions from `NewWindowRequested` args.
///
/// # Safety
/// Must be called on the UI STA thread owning `args`.
unsafe fn extract_popup_features(
    args: &ICoreWebView2NewWindowRequestedEventArgs,
) -> (bool, Option<u32>, Option<u32>) {
    let mut is_popup = false;
    let mut popup_w = None;
    let mut popup_h = None;
    if let Ok(features) = args.WindowFeatures() {
        let mut has_size = windows::core::BOOL(0);
        let mut has_pos = windows::core::BOOL(0);
        let _ = features.HasSize(&mut has_size);
        let _ = features.HasPosition(&mut has_pos);
        is_popup = has_size.as_bool() || has_pos.as_bool();
        if has_size.as_bool() {
            let (mut w, mut h) = (0u32, 0u32);
            if features.Width(&mut w).is_ok() && w > 0 {
                popup_w = Some(w);
            }
            if features.Height(&mut h).is_ok() && h > 0 {
                popup_h = Some(h);
            }
        }
    }
    (is_popup, popup_w, popup_h)
}

/// Executes the resolved `NewWindowPolicy` decision while never handing popups to unhooked Edge.
///
/// # Safety
/// Must be called on the UI STA thread owning `args`.
unsafe fn dispatch_new_window_policy(
    args: &ICoreWebView2NewWindowRequestedEventArgs,
    ctx: &NewWindowCtx,
    policy: NewWindowPolicy,
    clean_url: String,
) {
    match policy {
        NewWindowPolicy::AllowOAuthOpener => {
            if let Ok(deferral) = args.GetDeferral() {
                let request_id = uuid::Uuid::new_v4().to_string();
                if store_pending_oauth_popup(
                    request_id.clone(),
                    ctx.tab_id.clone(),
                    args.clone(),
                    deferral,
                ) {
                    if ctx
                        .proxy
                        .send_event(UserEvent::OpenOAuthPopup {
                            request_id: request_id.clone(),
                            source_tab_id: ctx.tab_id.clone(),
                            url: clean_url,
                        })
                        .is_err()
                    {
                        let _ = complete_oauth_popup(&request_id, None);
                    }
                } else {
                    let _ = args.SetHandled(true);
                }
            } else {
                let _ = args.SetHandled(true);
                let _ = ctx.proxy.send_event(UserEvent::OpenNewTab {
                    url: clean_url,
                    source_tab_id: ctx.tab_id.clone(),
                    activate: true,
                });
            }
        }
        NewWindowPolicy::Block => {
            let _ = args.SetHandled(true);
        }
        NewWindowPolicy::OpenInManagedWindow { url, width, height } => {
            let _ = args.SetHandled(true);
            let current_ws =
                workspace_id_for_tab(&ctx.tab_id).unwrap_or_else(|| ctx.workspace_id.clone());
            let _ = ctx.proxy.send_event(UserEvent::CreateWindow {
                payload: crate::browser::DetachedWindowPayload {
                    url: Some(url),
                    workspace_id: Some(current_ws),
                    is_private: Some(ctx.is_private),
                    width,
                    height,
                    size_is_logical: true,
                    ..Default::default()
                },
                source_window_id: Some(
                    accelerators::window_id_for_tab(&ctx.tab_id).unwrap_or(ctx.window_id),
                ),
            });
        }
        NewWindowPolicy::OpenInManagedTab { url, activate } => {
            let _ = args.SetHandled(true);
            let _ = ctx.proxy.send_event(UserEvent::OpenNewTab {
                url,
                source_tab_id: ctx.tab_id.clone(),
                activate,
            });
        }
    }
}

/// Attaches the `NewWindowRequested` handler; never calls `SetHandled(false)` for arbitrary popups.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid `ICoreWebView2`.
pub(super) unsafe fn attach_new_window_handler(core: &ICoreWebView2, ctx: NewWindowCtx) {
    let nw_handler = NewWindowRequestedEventHandler::create(Box::new(move |sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut uri_raw = PWSTR::null();
        if args.Uri(&mut uri_raw).is_err() {
            return Ok(());
        }
        let raw_url = take_pwstr(uri_raw);
        if is_chrome_scheme_uri(&raw_url) || raw_url.is_empty() {
            let _ = args.SetHandled(true);
            return Ok(());
        }
        if should_passthrough_external_navigation(&raw_url) {
            let _ = args.SetHandled(true);
            if let Some(ref core_sender) = sender {
                let mut src_raw = PWSTR::null();
                let source_url = if core_sender.Source(&mut src_raw).is_ok() {
                    take_pwstr(src_raw)
                } else {
                    String::new()
                };
                permissions::handle_external_uri_from_new_window(
                    core_sender.as_raw() as usize,
                    &source_url,
                    &raw_url,
                    ctx.is_private,
                );
            }
            return Ok(());
        }

        let allowed = ctx
            .shield
            .read()
            .map(|g| g.is_url_allowed(&raw_url))
            .unwrap_or(false);
        if !allowed {
            let _ = args.SetHandled(true);
            return Ok(());
        }
        let popup_threat = ctx
            .shield
            .read()
            .ok()
            .and_then(|g| g.check_main_frame_threat(&raw_url));
        if let Some(t) = popup_threat {
            let _ = args.SetHandled(true);
            let _ = ctx.proxy.send_event(UserEvent::ShieldBlockedRequest {
                tab_id: ctx.tab_id.clone(),
                url: raw_url,
                resource_type: "document".to_string(),
                category: t.kind,
                rule_matched: t.rule.unwrap_or_else(|| "aether:safe-browsing".to_string()),
                timestamp: aether_core::models::now_millis(),
            });
            resource_filter::emit_shield_stats_changed_coalesced(&ctx.proxy);
            return Ok(());
        }

        let mut user_initiated = windows::core::BOOL(0);
        let _ = args.IsUserInitiated(&mut user_initiated);
        let is_user_initiated = user_initiated.as_bool();
        if !is_user_initiated {
            let block_popup = ctx
                .shield
                .read()
                .map(|g| {
                    if g.config().enabled && g.config().block_popups {
                        g.record_popup_blocked();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if block_popup {
                let _ = args.SetHandled(true);
                resource_filter::emit_shield_stats_changed_coalesced(&ctx.proxy);
                return Ok(());
            }
        }

        let (is_popup, popup_w, popup_h) = extract_popup_features(&args);
        let clean_url = ctx
            .shield
            .lock()
            .map(|mut g| g.sanitize_url(&raw_url))
            .unwrap_or(raw_url);
        let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
        let middle = (GetKeyState(VK_MBUTTON.0 as i32) as u16 & 0x8000) != 0;
        let recent = take_recent_background_link_click(&ctx.tab_id);
        let open_in_background = should_open_new_window_in_background(recent, ctrl, middle, shift);

        let policy = decide_new_window_policy(
            &clean_url,
            is_popup,
            popup_w,
            popup_h,
            open_in_background,
            is_user_initiated,
        );
        dispatch_new_window_policy(&args, &ctx, policy, clean_url);
        Ok(())
    }));
    let mut token = 0i64;
    let _ = core.add_NewWindowRequested(&nw_handler, &mut token);
}
