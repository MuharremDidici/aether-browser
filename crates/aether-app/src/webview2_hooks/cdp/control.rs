use super::super::AsWebViewRef;
use super::build_clear_origin_storage_cdp_params;
use serde_json::json;
use std::sync::{Arc, Mutex};
use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
use windows::core::{w, HSTRING};

/// Triggers V8/Blink garbage collection on a WebView2 instance via CDP `HeapProfiler.collectGarbage`.
pub fn collect_garbage_cdp<W: AsWebViewRef + ?Sized>(webview: &W) -> bool {
    // SAFETY: Invokes a CDP method on `webview`'s live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            return false;
        };
        core.CallDevToolsProtocolMethod(w!("HeapProfiler.collectGarbage"), w!("{}"), None)
            .is_ok()
    }
}

/// Applies real Opera GX+ per-tab network throttling via Chrome DevTools Protocol
/// (`Network.enable` + `Network.emulateNetworkConditions`, and `Network.disable` when off).
pub fn apply_network_throttle_cdp<W: AsWebViewRef + ?Sized>(
    webview: &W,
    enabled: bool,
    download_kbps: u64,
    upload_kbps: u64,
) -> bool {
    // SAFETY: Invokes CDP `Network.*` methods on `webview`'s live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            return false;
        };
        if !enabled {
            let reset = json!({
                "offline": false,
                "latency": 0,
                "downloadThroughput": -1,
                "uploadThroughput": -1
            })
            .to_string();
            let _ = core.CallDevToolsProtocolMethod(
                w!("Network.emulateNetworkConditions"),
                &HSTRING::from(reset),
                None,
            );
            return core
                .CallDevToolsProtocolMethod(w!("Network.disable"), w!("{}"), None)
                .is_ok();
        }
        let _ = core.CallDevToolsProtocolMethod(w!("Network.enable"), w!("{}"), None);
        let dl_bps: i64 = if download_kbps > 0 {
            (download_kbps.saturating_mul(1024)) as i64
        } else {
            -1
        };
        let ul_bps: i64 = if upload_kbps > 0 {
            (upload_kbps.saturating_mul(1024)) as i64
        } else {
            -1
        };
        let params = json!({
            "offline": false,
            "latency": 0,
            "downloadThroughput": dl_bps,
            "uploadThroughput": ul_bps
        })
        .to_string();
        let params_h = HSTRING::from(params);
        core.CallDevToolsProtocolMethod(w!("Network.emulateNetworkConditions"), &params_h, None)
            .is_ok()
    }
}

/// Clears origin storage (`cookies,local_storage,indexeddb,cache_storage,service_workers`)
/// via CDP `Storage.clearDataForOrigin`, invoking `on_done(ok)` when CDP completes.
pub fn clear_origin_storage_cdp_with_done<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    origin: &str,
    on_done: F,
) -> bool
where
    F: FnOnce(bool) + Send + 'static,
{
    let cb_slot = Arc::new(Mutex::new(Some(on_done)));
    let Some(params) = build_clear_origin_storage_cdp_params(origin) else {
        if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
            cb(false);
        }
        return false;
    };
    // SAFETY: Invokes CDP `Storage.clearDataForOrigin` on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(false);
            }
            return false;
        };
        let params_h = HSTRING::from(params);
        let cb_done = cb_slot.clone();
        let handler =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, _raw| {
                if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                    cb(hr.is_ok());
                }
                Ok(())
            }));
        if core
            .CallDevToolsProtocolMethod(w!("Storage.clearDataForOrigin"), &params_h, &handler)
            .is_err()
        {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(false);
            }
            return false;
        }
        true
    }
}

/// Clears origin storage (`cookies,local_storage,indexeddb,cache_storage,service_workers`)
/// via CDP `Storage.clearDataForOrigin` for Forgetful Browsing.
#[allow(dead_code)]
pub fn clear_origin_storage_cdp<W: AsWebViewRef + ?Sized>(webview: &W, origin: &str) -> bool {
    clear_origin_storage_cdp_with_done(webview, origin, |_| {})
}
