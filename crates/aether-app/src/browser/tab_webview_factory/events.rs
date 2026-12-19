//! Native WebView2 title and navigation-loading event handler attachment.

use crate::events::UserEvent;
use crate::webview2_hooks::AetherWebView;
use tao::event_loop::EventLoopProxy;

#[cfg(target_os = "windows")]
pub(super) fn attach_tab_webview_events(
    awv: &AetherWebView,
    tab_id: &str,
    proxy: &EventLoopProxy<UserEvent>,
) {
    use webview2_com::{
        take_pwstr, DocumentTitleChangedEventHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler,
    };
    use windows::core::PWSTR;

    let core = awv.core_webview2();
    // SAFETY: `core` is a live `ICoreWebView2` COM interface owned by `awv` on the UI STA thread;
    // the event handler COM wrappers stay alive for the lifetime of the registration token, and
    // every `PWSTR` returned by WebView2 is freed via `take_pwstr`.
    unsafe {
        let tid_title = tab_id.to_string();
        let proxy_title = proxy.clone();
        let title_handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(sender) = sender {
                let mut raw = PWSTR::null();
                if sender.DocumentTitle(&mut raw).is_ok() {
                    let title = take_pwstr(raw);
                    if !title.is_empty() && !title.eq_ignore_ascii_case("about:blank") {
                        let _ = proxy_title.send_event(UserEvent::TabTitleChanged {
                            tab_id: tid_title.clone(),
                            title,
                        });
                    }
                }
            }
            Ok(())
        }));
        let mut tok_title = 0i64;
        let _ = core.add_DocumentTitleChanged(&title_handler, &mut tok_title);

        let tid_start = tab_id.to_string();
        let proxy_start = proxy.clone();
        let start_handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let is_blank = args
                .as_ref()
                .and_then(|a| {
                    let mut raw = PWSTR::null();
                    a.Uri(&mut raw).ok().map(|_| take_pwstr(raw))
                })
                .is_some_and(|u| u.eq_ignore_ascii_case("about:blank"));
            if !is_blank {
                let _ = proxy_start.send_event(UserEvent::TabLoadingChanged {
                    tab_id: tid_start.clone(),
                    loading: true,
                });
            }
            Ok(())
        }));
        let mut tok_start = 0i64;
        let _ = core.add_NavigationStarting(&start_handler, &mut tok_start);

        let tid_done = tab_id.to_string();
        let proxy_done = proxy.clone();
        let done_handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            let _ = proxy_done.send_event(UserEvent::TabLoadingChanged {
                tab_id: tid_done.clone(),
                loading: false,
            });
            Ok(())
        }));
        let mut tok_done = 0i64;
        let _ = core.add_NavigationCompleted(&done_handler, &mut tok_done);
    }
}

#[cfg(not(target_os = "windows"))]
pub(super) fn attach_tab_webview_events(
    _awv: &AetherWebView,
    _tab_id: &str,
    _proxy: &EventLoopProxy<UserEvent>,
) {
}
