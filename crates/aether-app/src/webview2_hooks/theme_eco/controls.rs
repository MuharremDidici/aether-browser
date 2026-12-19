//! Live WebView2 profile/settings controls: color scheme, tracking prevention, mute, zoom,
//! User-Agent presets, and browsing data clearing.

#[cfg(target_os = "windows")]
mod imp {
    use super::super::flags::map_theme_to_color_scheme_name;
    use crate::webview2_hooks::AsWebViewRef;
    use std::sync::{Arc, Mutex};
    use webview2_com::ClearBrowsingDataCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile2, ICoreWebView2Profile3, ICoreWebView2Settings2, ICoreWebView2_13,
        ICoreWebView2_8, COREWEBVIEW2_BROWSING_DATA_KINDS,
        COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE,
        COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES,
        COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB,
        COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED,
        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE, COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
    };
    use windows::core::{Interface, HSTRING};

    /// Sets `ICoreWebView2Profile::SetPreferredColorScheme` so websites (`prefers-color-scheme`)
    /// and native WebView2 surfaces track Aether's active theme.
    pub fn set_preferred_color_scheme<W: AsWebViewRef + ?Sized>(webview: &W, theme: &str) {
        let scheme = match map_theme_to_color_scheme_name(theme) {
            "light" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            "dark" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
            _ => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
        };
        // SAFETY: Sets `PreferredColorScheme` on the live `ICoreWebView2Profile` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                    if let Ok(profile) = core13.Profile() {
                        let _ = profile.SetPreferredColorScheme(scheme);
                    }
                }
            }
        }
    }

    /// Updates WebView2 Tracking Prevention level on a live WebView2 profile:
    /// `STRICT` when `strict` is true, `BALANCED` when `block_third_party_cookies` is true,
    /// else `NONE`.
    pub fn update_tracking_prevention_with_strict<W: AsWebViewRef + ?Sized>(
        webview: &W,
        block_third_party_cookies: bool,
        strict: bool,
    ) {
        // SAFETY: Sets `PreferredTrackingPreventionLevel` on a live `ICoreWebView2Profile3` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                    if let Ok(profile) = core13.Profile() {
                        if let Ok(profile3) = profile.cast::<ICoreWebView2Profile3>() {
                            let level = if strict {
                                COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT
                            } else if block_third_party_cookies {
                                COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED
                            } else {
                                COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE
                            };
                            let _ = profile3.SetPreferredTrackingPreventionLevel(level);
                        }
                    }
                }
            }
        }
    }

    /// Updates WebView2 Tracking Prevention level on a live WebView2 profile.
    /// Uses `BALANCED` instead of `STRICT` when enabled so cross-domain OAuth/SSO & anti-bot
    /// flows (e.g. X/Twitter, Arkose, Google Sign-In) are not broken while Shield enforces tracker rules.
    #[allow(dead_code)]
    pub fn update_tracking_prevention<W: AsWebViewRef + ?Sized>(
        webview: &W,
        block_third_party_cookies: bool,
    ) {
        update_tracking_prevention_with_strict(webview, block_third_party_cookies, false);
    }

    pub fn set_webview_muted<W: AsWebViewRef + ?Sized>(webview: &W, muted: bool) {
        // SAFETY: Toggles audio mute on a live `ICoreWebView2_8` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
                    let _ = core8.SetIsMuted(muted);
                }
            }
        }
    }

    pub fn set_zoom_factor<W: AsWebViewRef + ?Sized>(webview: &W, factor: f64) {
        if let Some(ctrl) = webview.wv_controller() {
            // SAFETY: Updates zoom factor on a live `ICoreWebView2Controller` on the UI STA thread.
            unsafe {
                let _ = ctrl.SetZoomFactor(factor);
            }
        }
    }

    /// Sets User-Agent preset; `"default"` or empty string resets back to WebView2's native UA.
    pub fn apply_user_agent_preset<W: AsWebViewRef + ?Sized>(webview: &W, preset: &str) {
        let ua = match preset {
            "default" | "" => "",
            "chrome-win" => "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            "chrome-mac" => "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            "mobile-ios" => "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1",
            _ => return,
        };
        // SAFETY: Updates User-Agent on a live `ICoreWebView2Settings2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if let Ok(settings) = core.Settings() {
                    if let Ok(settings2) = settings.cast::<ICoreWebView2Settings2>() {
                        let _ = settings2.SetUserAgent(&HSTRING::from(ua));
                    }
                }
            }
        }
    }

    pub fn clear_webview2_browsing_data<W: AsWebViewRef + ?Sized>(webview: &W) {
        clear_webview2_browsing_data_with_done(webview, |_| {});
    }

    pub fn clear_webview2_browsing_data_with_done<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        on_done: F,
    ) where
        F: FnOnce(bool) + Send + 'static,
    {
        let cb_slot = Arc::new(Mutex::new(Some(on_done)));
        // SAFETY: Invokes `ICoreWebView2Profile2::ClearBrowsingDataAll` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                    if let Ok(profile) = core13.Profile() {
                        if let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() {
                            let cb_done = Arc::clone(&cb_slot);
                            let handler =
                                ClearBrowsingDataCompletedHandler::create(Box::new(move |hr| {
                                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take())
                                    {
                                        cb(hr.is_ok());
                                    }
                                    Ok(())
                                }));
                            if profile2.ClearBrowsingDataAll(&handler).is_ok() {
                                return;
                            }
                        }
                    }
                }
            }
        }
        if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
            cb(false);
        }
    }

    pub fn clear_webview2_browsing_data_granular<W: AsWebViewRef + ?Sized>(
        webview: &W,
        cookies: bool,
        cache: bool,
        local_storage: bool,
        range_ms: Option<u64>,
    ) {
        clear_webview2_browsing_data_granular_with_done(
            webview,
            cookies,
            cache,
            local_storage,
            range_ms,
            |_| {},
        );
    }

    pub fn clear_webview2_browsing_data_granular_with_done<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        cookies: bool,
        cache: bool,
        local_storage: bool,
        range_ms: Option<u64>,
        on_done: F,
    ) where
        F: FnOnce(bool) + Send + 'static,
    {
        let mut bits: i32 = 0;
        if cookies {
            bits |= COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES.0;
        }
        if cache {
            bits |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0
                | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE.0;
        }
        if local_storage {
            bits |= COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE.0
                | COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB.0
                | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE.0;
        }
        if bits == 0 {
            on_done(true);
            return;
        }
        let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(bits);
        let cb_slot = Arc::new(Mutex::new(Some(on_done)));
        // SAFETY: Invokes granular `ClearBrowsingData*` on a live `ICoreWebView2Profile2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                    if let Ok(profile) = core13.Profile() {
                        if let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() {
                            let cb_done = Arc::clone(&cb_slot);
                            let handler =
                                ClearBrowsingDataCompletedHandler::create(Box::new(move |hr| {
                                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take())
                                    {
                                        cb(hr.is_ok());
                                    }
                                    Ok(())
                                }));
                            let res = if let Some(ms) = range_ms.filter(|&v| v > 0) {
                                let end_secs = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs_f64())
                                    .unwrap_or(0.0);
                                let start_secs = (end_secs - (ms as f64 / 1000.0)).max(0.0);
                                profile2.ClearBrowsingDataInTimeRange(
                                    kinds, start_secs, end_secs, &handler,
                                )
                            } else {
                                profile2.ClearBrowsingData(kinds, &handler)
                            };
                            if res.is_ok() {
                                return;
                            }
                        }
                    }
                }
            }
        }
        if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
            cb(false);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use crate::webview2_hooks::AsWebViewRef;

    pub fn set_preferred_color_scheme<W: AsWebViewRef + ?Sized>(_webview: &W, _theme: &str) {}
    pub fn update_tracking_prevention_with_strict<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _block_third_party_cookies: bool,
        _strict: bool,
    ) {
    }
    #[allow(dead_code)]
    pub fn update_tracking_prevention<W: AsWebViewRef + ?Sized>(
        webview: &W,
        block_third_party_cookies: bool,
    ) {
        update_tracking_prevention_with_strict(webview, block_third_party_cookies, false);
    }
    pub fn set_webview_muted<W: AsWebViewRef + ?Sized>(_webview: &W, _muted: bool) {}
    pub fn set_zoom_factor<W: AsWebViewRef + ?Sized>(_webview: &W, _factor: f64) {}
    pub fn apply_user_agent_preset<W: AsWebViewRef + ?Sized>(_webview: &W, _preset: &str) {}
    pub fn clear_webview2_browsing_data<W: AsWebViewRef + ?Sized>(_webview: &W) {}
    pub fn clear_webview2_browsing_data_granular<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _cookies: bool,
        _cache: bool,
        _local_storage: bool,
        _range_ms: Option<u64>,
    ) {
    }
    pub fn clear_webview2_browsing_data_granular_with_done<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _cookies: bool,
        _cache: bool,
        _local_storage: bool,
        _range_ms: Option<u64>,
        on_done: F,
    ) where
        F: FnOnce(bool) + Send + 'static,
    {
        on_done(true);
    }
}

pub use imp::{
    apply_user_agent_preset, clear_webview2_browsing_data, clear_webview2_browsing_data_granular,
    clear_webview2_browsing_data_granular_with_done, set_preferred_color_scheme, set_webview_muted,
    set_zoom_factor, update_tracking_prevention_with_strict,
};
