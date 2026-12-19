use super::super::build_site_boost_script;
use super::super::resource_filter;
use super::nav_lifecycle::is_http_or_https_uri;
use super::policy::{wrap_site_delta_script, SiteDeltaTracker};
use crate::app_runtime::SharedShield;
use crate::events::UserEvent;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2_2};
use webview2_com::{take_pwstr, DOMContentLoadedEventHandler, SourceChangedEventHandler};
use windows::core::{Interface, HSTRING, PWSTR};

/// Evaluates and executes per-site Shield cosmetic delta JS once per navigation/URL/generation.
///
/// # Safety
/// Must be called on the UI STA thread owning `sender` while `sender` is a valid `ICoreWebView2`.
unsafe fn inject_site_delta_if_needed(
    sender: &ICoreWebView2,
    current_url: &str,
    shield: &SharedShield,
    delta_tracker: &Mutex<SiteDeltaTracker>,
) {
    let shield_gen = resource_filter::current_shield_cosmetic_generation();
    let should_inject = delta_tracker
        .lock()
        .map(|mut t| t.should_inject_for_event(current_url, shield_gen))
        .unwrap_or(false);
    if !should_inject {
        return;
    }
    let site_js = shield
        .read()
        .map(|g| g.site_cosmetic_delta_script(current_url))
        .unwrap_or_default();
    let wrapped_js = wrap_site_delta_script(current_url, &site_js);
    if !wrapped_js.is_empty() {
        let _ = sender.ExecuteScript(&HSTRING::from(wrapped_js), None);
    }
}

/// Attaches the `SourceChanged` handler for SPA `pushState`/`replaceState` URL updates and cosmetics.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid `ICoreWebView2`.
pub(super) unsafe fn attach_source_changed_handler(
    core: &ICoreWebView2,
    tab_id: &str,
    shield: Arc<SharedShield>,
    current_top_url: Arc<Mutex<String>>,
    site_delta_tracker: Arc<Mutex<SiteDeltaTracker>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    let tab_id = tab_id.to_string();
    let src_handler = SourceChangedEventHandler::create(Box::new(move |sender, _args| {
        let Some(sender) = sender else {
            return Ok(());
        };
        let mut src_raw = PWSTR::null();
        if sender.Source(&mut src_raw).is_ok() {
            let current_url = take_pwstr(src_raw);
            if is_http_or_https_uri(&current_url) {
                let changed = current_top_url
                    .lock()
                    .map(|mut top| {
                        if *top != current_url {
                            *top = current_url.clone();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if changed {
                    let _ = proxy.send_event(UserEvent::TabNavigated {
                        tab_id: tab_id.clone(),
                        url: current_url.clone(),
                    });
                }
                inject_site_delta_if_needed(&sender, &current_url, &shield, &site_delta_tracker);
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    let _ = core.add_SourceChanged(&src_handler, &mut token);
}

/// Attaches the `DOMContentLoaded` handler for site cosmetics fallback and Site Boost CSS.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid `ICoreWebView2`.
pub(super) unsafe fn attach_dom_content_loaded_handler(
    core: &ICoreWebView2,
    shield: Arc<SharedShield>,
    boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    site_delta_tracker: Arc<Mutex<SiteDeltaTracker>>,
) {
    let Ok(core2) = core.cast::<ICoreWebView2_2>() else {
        return;
    };
    let dom_handler = DOMContentLoadedEventHandler::create(Box::new(move |sender, _args| {
        let Some(sender) = sender else {
            return Ok(());
        };
        let mut src_raw = PWSTR::null();
        if sender.Source(&mut src_raw).is_ok() {
            let current_url = take_pwstr(src_raw);
            if !current_url.is_empty() {
                if is_http_or_https_uri(&current_url) {
                    inject_site_delta_if_needed(
                        &sender,
                        &current_url,
                        &shield,
                        &site_delta_tracker,
                    );
                }
                if let Ok(parsed) = url::Url::parse(&current_url) {
                    let origin = parsed.origin().ascii_serialization();
                    let boost_css = boost_css_map
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&origin).cloned());
                    if let Some(css) = boost_css {
                        if !css.trim().is_empty() {
                            let boost_js = build_site_boost_script(&css);
                            let _ = sender.ExecuteScript(&HSTRING::from(boost_js), None);
                        }
                    }
                }
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    let _ = core2.add_DOMContentLoaded(&dom_handler, &mut token);
}
