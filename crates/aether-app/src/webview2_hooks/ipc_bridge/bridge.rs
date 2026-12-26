use super::super::AsWebViewRef;
use super::scripts::build_combined_page_bridge_js;
use super::{
    parse_inline_autofill_request, parse_selection_bridge_message, verify_webmessage_origin,
    verify_webmessage_token, SelectionBridgeAction,
};
use crate::app_runtime::LocaleStrings;
use crate::events::UserEvent;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use webview2_com::{take_pwstr, WebMessageReceivedEventHandler};
use windows::core::{HSTRING, PWSTR};

#[derive(Clone)]
pub(super) struct TabBridgeTokens {
    pub(super) inbound_auth: String,
    pub(super) outbound_nonce: String,
    /// Dedicated 256-bit inbound auth token scoped strictly to Element Zapper (`__aetherZapper`)
    /// messages so on-demand `ExecuteScript` zapper injection never receives `inbound_auth`.
    pub(super) zapper_inbound_token: String,
    pub(super) zapper_stop_nonce: String,
}

impl Drop for TabBridgeTokens {
    fn drop(&mut self) {
        aether_vault::zeroize_string(&mut self.inbound_auth);
        aether_vault::zeroize_string(&mut self.outbound_nonce);
        aether_vault::zeroize_string(&mut self.zapper_inbound_token);
        aether_vault::zeroize_string(&mut self.zapper_stop_nonce);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BridgeMessageAuth {
    FullBridge,
    ZapperOnly,
    Rejected,
}

pub(super) fn classify_bridge_message_auth(
    val: &Value,
    expected_inbound: &str,
    expected_zapper: &str,
) -> BridgeMessageAuth {
    let Some(provided) = val.get("__aetherToken").and_then(|v| v.as_str()) else {
        return BridgeMessageAuth::Rejected;
    };
    if verify_webmessage_token(provided, expected_inbound) {
        BridgeMessageAuth::FullBridge
    } else if verify_webmessage_token(provided, expected_zapper) {
        BridgeMessageAuth::ZapperOnly
    } else {
        BridgeMessageAuth::Rejected
    }
}

pub(super) fn parse_zapper_bridge_message(val: &Value) -> Option<(String, bool)> {
    let zapper_obj = val.get("__aetherZapper")?;
    let action = zapper_obj
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match action {
        "selected" => {
            let selector = zapper_obj
                .get("selector")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .chars()
                .take(512)
                .collect::<String>();
            let stopped = zapper_obj
                .get("stopped")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            (!selector.is_empty()).then_some((selector, stopped))
        }
        "stopped" => Some((String::new(), true)),
        _ => None,
    }
}

static TAB_BRIDGE_TOKENS: LazyLock<Mutex<HashMap<String, TabBridgeTokens>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn get_tab_bridge_tokens(tab_id: &str) -> Option<TabBridgeTokens> {
    TAB_BRIDGE_TOKENS
        .lock()
        .ok()
        .and_then(|map| map.get(tab_id).cloned())
}

pub(super) fn get_tab_outbound_token(tab_id: &str) -> Option<String> {
    get_tab_bridge_tokens(tab_id).map(|t| t.outbound_nonce.clone())
}

pub fn cleanup_tab_bridge_token(tab_id: &str) {
    if let Ok(mut map) = TAB_BRIDGE_TOKENS.lock() {
        // Removing and dropping `TabBridgeTokens` zeroizes all four tokens via `Drop`.
        let _ = map.remove(tab_id);
    }
}

/// Posts a JSON string directly to a WebView2 page via `ICoreWebView2::PostWebMessageAsJson`.
/// Returns `false` on non-Windows or if `CoreWebView2` / `PostWebMessageAsJson` fails.
pub fn post_chrome_json<W: AsWebViewRef + ?Sized>(webview: &W, json: &str) -> bool {
    // SAFETY: Invokes COM `ICoreWebView2::PostWebMessageAsJson` on the live UI STA WebView2 instance.
    unsafe {
        let Some(core) = webview.wv_core() else {
            return false;
        };
        let json_h = HSTRING::from(json);
        core.PostWebMessageAsJson(&json_h).is_ok()
    }
}

/// Registers the per-tab page WebMessage bridge script and authenticated COM message handler.
///
/// # Safety
/// Must be called on the WebView2 UI STA thread with a valid `ICoreWebView2` interface pointer.
pub(in crate::webview2_hooks) unsafe fn attach_page_webmessage_bridge(
    core: &ICoreWebView2,
    tab_id: &str,
    window_id: WindowId,
    current_top_url: Arc<Mutex<String>>,
    locale: &LocaleStrings,
    proxy: EventLoopProxy<UserEvent>,
) {
    let auth_token = (*aether_vault::generate_hex_token_256()).clone();
    let outbound_nonce = (*aether_vault::generate_hex_token_256()).clone();
    let zapper_inbound_token = (*aether_vault::generate_hex_token_256()).clone();
    let zapper_stop_nonce = (*aether_vault::generate_hex_token_256()).clone();
    if let Ok(mut map) = TAB_BRIDGE_TOKENS.lock() {
        map.insert(
            tab_id.to_string(),
            TabBridgeTokens {
                inbound_auth: auth_token.clone(),
                outbound_nonce: outbound_nonce.clone(),
                zapper_inbound_token: zapper_inbound_token.clone(),
                zapper_stop_nonce,
            },
        );
    }
    let combined_js = build_combined_page_bridge_js(&auth_token, &outbound_nonce, locale);
    if let Err(err) = core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(combined_js), None) {
        eprintln!("[aether-webview2] AddScriptToExecuteOnDocumentCreated (bridge) failed: {err}");
    }
    let link_js = super::super::tab_hooks::link_click_tracker_js(&auth_token);
    if let Err(err) = core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(link_js), None) {
        eprintln!(
            "[aether-webview2] AddScriptToExecuteOnDocumentCreated (link_click) failed: {err}"
        );
    }

    let tab_id_msg = tab_id.to_string();
    let expected_token = auth_token;
    let expected_zapper_token = zapper_inbound_token;
    let msg_handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut source_raw = PWSTR::null();
        if args.Source(&mut source_raw).is_err() {
            return Ok(());
        }
        let source_url = take_pwstr(source_raw);
        if source_url.is_empty() || super::super::navigation_gate::is_chrome_scheme_uri(&source_url)
        {
            return Ok(());
        }
        let mut raw = PWSTR::null();
        if args.TryGetWebMessageAsString(&mut raw).is_ok() {
            let s = zeroize::Zeroizing::new(take_pwstr(raw));
            if let Ok(mut val) = serde_json::from_str::<Value>(&s) {
                // Strictly enforce per-channel token separation:
                // - `expected_zapper_token` is accepted ONLY for `__aetherZapper` (`selected`/`stopped`).
                // - `expected_token` is accepted ONLY for document-created bridge messages (never zapper).
                match classify_bridge_message_auth(&val, &expected_token, &expected_zapper_token) {
                    BridgeMessageAuth::Rejected => return Ok(()),
                    BridgeMessageAuth::ZapperOnly => {
                        let top_url = current_top_url
                            .lock()
                            .ok()
                            .map(|s| s.clone())
                            .unwrap_or_default();
                        if verify_webmessage_origin(&source_url, &top_url).is_some() {
                            if let Some((selector, stopped)) = parse_zapper_bridge_message(&val) {
                                let _ = proxy.send_event(UserEvent::ZapperElementSelected {
                                    tab_id: tab_id_msg.clone(),
                                    selector,
                                    stopped,
                                });
                            }
                        }
                        return Ok(());
                    }
                    BridgeMessageAuth::FullBridge => {}
                }
                if let Some(click) =
                    super::super::tab_hooks::parse_authenticated_link_click_value(&val)
                {
                    let top_url = current_top_url
                        .lock()
                        .ok()
                        .map(|s| s.clone())
                        .unwrap_or_default();
                    if verify_webmessage_origin(&source_url, &top_url).is_some() {
                        super::super::navigation_gate::record_recent_background_link_click(
                            &tab_id_msg,
                            click.shift,
                        );
                    }
                    return Ok(());
                }
                if let Some(inline_req) = parse_inline_autofill_request(&val) {
                    let Some(verified_origin) =
                        verify_webmessage_origin(&source_url, &inline_req.origin)
                    else {
                        return Ok(());
                    };
                    let target_window = super::super::accelerators::window_id_for_tab(&tab_id_msg)
                        .unwrap_or(window_id);
                    let _ = proxy.send_event(UserEvent::InlineAutofillRequested {
                        window_id: target_window,
                        tab_id: tab_id_msg.clone(),
                        origin: verified_origin,
                        kind: inline_req.kind,
                        anchor_rect: inline_req.rect,
                    });
                    return Ok(());
                }
                if let Some(sel_action) = parse_selection_bridge_message(&val) {
                    match sel_action {
                        SelectionBridgeAction::Simple { action, text } => {
                            let _ = proxy.send_event(UserEvent::SelectionToolbarAction {
                                tab_id: tab_id_msg.clone(),
                                action,
                                text,
                            });
                        }
                        SelectionBridgeAction::Translate {
                            request_id,
                            text,
                            source_lang,
                            target_lang,
                            truncated,
                        } => {
                            let _ = proxy.send_event(UserEvent::SelectionTranslateRequested {
                                tab_id: tab_id_msg.clone(),
                                request_id,
                                text,
                                source_lang,
                                target_lang,
                                origin: "toolbar".to_string(),
                                truncated,
                            });
                        }
                        SelectionBridgeAction::TranslatePage => {
                            let _ = proxy.send_event(UserEvent::NativeContextAction {
                                tab_id: tab_id_msg.clone(),
                                action: "translate-page".to_string(),
                                payload: String::new(),
                            });
                        }
                        SelectionBridgeAction::SetTargetLang { target_lang } => {
                            let _ = proxy.send_event(UserEvent::SelectionToolbarAction {
                                tab_id: tab_id_msg.clone(),
                                action: "set-target-lang".to_string(),
                                text: target_lang,
                            });
                        }
                    }
                } else if let Some(pass_kind) = val.get("__aetherPassword").and_then(|v| v.as_str())
                {
                    let claimed_origin = val
                        .get("origin")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    let Some(origin) = verify_webmessage_origin(&source_url, claimed_origin) else {
                        return Ok(());
                    };
                    match pass_kind {
                        "form-detected" => {
                            let _ = proxy.send_event(UserEvent::PasswordFormDetected {
                                tab_id: tab_id_msg.clone(),
                                origin,
                                focused: false,
                            });
                        }
                        "field-focused" => {
                            let _ = proxy.send_event(UserEvent::PasswordFormDetected {
                                tab_id: tab_id_msg.clone(),
                                origin,
                                focused: true,
                            });
                        }
                        "submitted" => {
                            let title = val
                                .get("title")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .chars()
                                .take(256)
                                .collect::<String>();
                            let username = val
                                .get("username")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .chars()
                                .take(256)
                                .collect::<String>();
                            let password = zeroize::Zeroizing::new(
                                val.get("password")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .chars()
                                    .take(512)
                                    .collect::<String>(),
                            );
                            if let Some(Value::String(raw_pw)) = val.get_mut("password") {
                                zeroize::Zeroize::zeroize(raw_pw);
                            }
                            if !password.is_empty() {
                                let _ = proxy.send_event(UserEvent::PasswordFormSubmitted {
                                    tab_id: tab_id_msg.clone(),
                                    origin,
                                    title,
                                    username,
                                    password: password.as_str().to_string(),
                                });
                            }
                        }
                        _ => {}
                    }
                } else if let Some(media_obj) = val.get("__aetherMediaState") {
                    let is_pip = media_obj
                        .get("isPip")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let _ = proxy.send_event(UserEvent::TabMediaStateChanged {
                        tab_id: tab_id_msg.clone(),
                        is_pip,
                    });
                } else if let Some(scroll_y) = val.get("__aetherScrollY").and_then(|v| v.as_u64()) {
                    let clamped = u32::try_from(scroll_y).unwrap_or(u32::MAX);
                    let _ = proxy.send_event(UserEvent::TabScrollYChanged {
                        tab_id: tab_id_msg.clone(),
                        scroll_y: clamped,
                    });
                }
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    if let Err(err) = core.add_WebMessageReceived(&msg_handler, &mut token) {
        eprintln!("[aether-webview2] add_WebMessageReceived (bridge) failed: {err}");
    }
}
