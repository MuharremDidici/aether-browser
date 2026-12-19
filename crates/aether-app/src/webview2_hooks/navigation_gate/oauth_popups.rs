#[cfg(target_os = "windows")]
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::sync::{LazyLock, Mutex};
#[cfg(target_os = "windows")]
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Deferral, ICoreWebView2NewWindowRequestedEventArgs,
};

#[cfg(target_os = "windows")]
struct PendingOAuthPopup {
    source_tab_id: String,
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

#[cfg(target_os = "windows")]
// SAFETY: WebView2 COM pointers belong to the UI STA thread and are only resolved/cancelled
// on the UI thread event loop.
unsafe impl Send for PendingOAuthPopup {}

#[cfg(target_os = "windows")]
static PENDING_OAUTH_POPUPS: LazyLock<Mutex<HashMap<String, PendingOAuthPopup>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(target_os = "windows")]
pub(super) fn store_pending_oauth_popup(
    request_id: String,
    source_tab_id: String,
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
) -> bool {
    PENDING_OAUTH_POPUPS
        .lock()
        .map(|mut map| {
            map.insert(
                request_id,
                PendingOAuthPopup {
                    source_tab_id,
                    args,
                    deferral,
                },
            );
            true
        })
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
pub fn complete_oauth_popup(request_id: &str, core_webview: Option<&ICoreWebView2>) -> bool {
    let pending = PENDING_OAUTH_POPUPS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(request_id));
    let Some(entry) = pending else {
        return false;
    };
    // SAFETY: `entry.args` and `entry.deferral` are valid WebView2 COM objects captured
    // on the UI STA thread, and `complete_oauth_popup` is invoked on the same UI STA thread.
    unsafe {
        let mut attached = false;
        if let Some(core) = core_webview {
            if entry.args.SetNewWindow(core).is_ok() {
                attached = true;
            }
        }
        let _ = entry.args.SetHandled(true);
        let _ = entry.deferral.Complete();
        attached
    }
}

#[cfg(target_os = "windows")]
pub fn cancel_pending_oauth_popups_for_tab(tab_id: &str) {
    let cancelled: Vec<PendingOAuthPopup> = PENDING_OAUTH_POPUPS
        .lock()
        .ok()
        .map(|mut map| {
            let ids: Vec<String> = map
                .iter()
                .filter(|(_, p)| p.source_tab_id == tab_id)
                .map(|(k, _)| k.clone())
                .collect();
            ids.into_iter().filter_map(|id| map.remove(&id)).collect()
        })
        .unwrap_or_default();
    for entry in cancelled {
        // SAFETY: Cancels deferred WebView2 popup requests on the UI STA thread that owns them.
        unsafe {
            let _ = entry.args.SetHandled(true);
            let _ = entry.deferral.Complete();
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn complete_oauth_popup(_request_id: &str, _core_webview: Option<&()>) -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn cancel_pending_oauth_popups_for_tab(_tab_id: &str) {}
