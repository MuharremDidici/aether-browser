use super::super::AsWebViewRef;
use super::BrowserExtensionInfo;
use std::path::Path;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2BrowserExtension, ICoreWebView2BrowserExtensionList, ICoreWebView2Profile,
    ICoreWebView2Profile7, ICoreWebView2_13,
};
use webview2_com::{
    take_pwstr, BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
    ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};

fn read_extension_info(ext: &ICoreWebView2BrowserExtension) -> Option<BrowserExtensionInfo> {
    // SAFETY: `ext` is a live COM `ICoreWebView2BrowserExtension` delivered on the UI STA thread.
    unsafe {
        let mut id_raw = PWSTR::null();
        ext.Id(&mut id_raw).ok()?;
        let id = take_pwstr(id_raw);

        let mut name_raw = PWSTR::null();
        let name = if ext.Name(&mut name_raw).is_ok() {
            take_pwstr(name_raw)
        } else {
            String::new()
        };

        let mut enabled = BOOL(0);
        let _ = ext.IsEnabled(&mut enabled);

        Some(BrowserExtensionInfo {
            id,
            name,
            enabled: enabled.as_bool(),
        })
    }
}

fn profile_from_webview<W: AsWebViewRef + ?Sized>(
    webview: &W,
) -> Result<ICoreWebView2Profile, String> {
    let core = webview
        .wv_core()
        .ok_or_else(|| "CoreWebView2 unavailable".to_string())?;
    let core13: ICoreWebView2_13 = core
        .cast()
        .map_err(|e| format!("ICoreWebView2_13 unavailable: {e}"))?;
    // SAFETY: Queries the COM `ICoreWebView2Profile` from a live `ICoreWebView2_13` on the UI STA thread.
    unsafe {
        core13
            .Profile()
            .map_err(|e| format!("CoreWebView2_13::Profile failed: {e}"))
    }
}

/// Loads an unpacked extension folder onto `profile` via `ICoreWebView2Profile7::AddBrowserExtension`.
pub fn add_browser_extension_on_profile<F>(
    profile: &ICoreWebView2Profile,
    unpacked_dir: &Path,
    on_done: F,
) where
    F: FnOnce(Result<BrowserExtensionInfo, String>) + Send + 'static,
{
    let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let finish = |res: Result<BrowserExtensionInfo, String>| {
        if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
            cb(res);
        }
    };

    let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
        finish(Err(
            "ICoreWebView2Profile7 unavailable (WebView2 runtime too old)".to_string(),
        ));
        return;
    };

    let path_h = HSTRING::from(unpacked_dir);
    let cb_done = std::sync::Arc::clone(&cb_slot);
    let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, ext| {
        let res = if hr.is_err() {
            Err(format!("AddBrowserExtension failed (hr={hr:?})"))
        } else if let Some(ext) = ext.as_ref() {
            read_extension_info(ext)
                .ok_or_else(|| "Failed to read added browser extension metadata".to_string())
        } else {
            Err("AddBrowserExtension returned null extension handle".to_string())
        };
        if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
            cb(res);
        }
        Ok(())
    }));

    // SAFETY: Invokes async `AddBrowserExtension` on a live `ICoreWebView2Profile7` on the UI STA thread.
    if let Err(e) = unsafe { profile7.AddBrowserExtension(&path_h, &handler) } {
        finish(Err(format!("AddBrowserExtension COM call failed: {e}")));
    }
}

/// Lists all extensions registered on `profile` via `ICoreWebView2Profile7::GetBrowserExtensions`.
#[allow(dead_code)]
pub fn get_browser_extensions_on_profile<F>(profile: &ICoreWebView2Profile, on_done: F)
where
    F: FnOnce(Result<Vec<BrowserExtensionInfo>, String>) + Send + 'static,
{
    let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let finish = |res: Result<Vec<BrowserExtensionInfo>, String>| {
        if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
            cb(res);
        }
    };

    let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
        finish(Err(
            "ICoreWebView2Profile7 unavailable (WebView2 runtime too old)".to_string(),
        ));
        return;
    };

    let cb_done = std::sync::Arc::clone(&cb_slot);
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
        let res = if hr.is_err() {
            Err(format!("GetBrowserExtensions failed (hr={hr:?})"))
        } else if let Some(list) = list {
            let mut out = Vec::new();
            // SAFETY: `list` is a live `ICoreWebView2BrowserExtensionList` supplied to this STA completion callback.
            unsafe {
                let mut count = 0u32;
                if list.Count(&mut count).is_ok() {
                    for i in 0..count {
                        if let Ok(ext) = list.GetValueAtIndex(i) {
                            if let Some(info) = read_extension_info(&ext) {
                                out.push(info);
                            }
                        }
                    }
                }
            }
            Ok(out)
        } else {
            Ok(Vec::new())
        };
        if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
            cb(res);
        }
        Ok(())
    }));

    // SAFETY: `profile7` is a live `ICoreWebView2Profile7` on the UI STA thread and `handler` stays alive via COM refcounting.
    if let Err(e) = unsafe { profile7.GetBrowserExtensions(&handler) } {
        finish(Err(format!("GetBrowserExtensions COM call failed: {e}")));
    }
}

fn find_extension_match(
    list: &ICoreWebView2BrowserExtensionList,
    primary_id: &str,
    fallback_name: Option<&str>,
) -> Option<ICoreWebView2BrowserExtension> {
    let mut by_name: Option<ICoreWebView2BrowserExtension> = None;
    // SAFETY: `list` is a valid `ICoreWebView2BrowserExtensionList` queried on the UI STA thread.
    unsafe {
        let mut count = 0u32;
        if list.Count(&mut count).is_ok() {
            for i in 0..count {
                if let Ok(ext) = list.GetValueAtIndex(i) {
                    if let Some(info) = read_extension_info(&ext) {
                        if info.id == primary_id {
                            return Some(ext);
                        }
                        if by_name.is_none()
                            && fallback_name
                                .is_some_and(|n| !n.is_empty() && info.name.eq_ignore_ascii_case(n))
                        {
                            by_name = Some(ext);
                        }
                    }
                }
            }
        }
    }
    by_name
}

/// Enables or disables a loaded extension on `profile` via `ICoreWebView2BrowserExtension::Enable`,
/// matching by `extension_id` (Chromium 32-char ID) first and optional `fallback_name` second.
pub fn set_browser_extension_enabled_on_profile_matching<F>(
    profile: &ICoreWebView2Profile,
    extension_id: &str,
    fallback_name: Option<&str>,
    enabled: bool,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let finish = |res: Result<(), String>| {
        if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
            cb(res);
        }
    };

    let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
        finish(Err("ICoreWebView2Profile7 unavailable".to_string()));
        return;
    };

    let target_id = extension_id.to_string();
    let target_name = fallback_name.map(str::to_string);
    let cb_done = std::sync::Arc::clone(&cb_slot);
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
        if hr.is_err() {
            if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                cb(Err(format!("GetBrowserExtensions failed (hr={hr:?})")));
            }
            return Ok(());
        }
        let matched = list
            .as_ref()
            .and_then(|l| find_extension_match(l, &target_id, target_name.as_deref()));
        let Some(ext) = matched else {
            if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                cb(Err(format!("Extension not found: {target_id}")));
            }
            return Ok(());
        };
        let cb_enable = std::sync::Arc::clone(&cb_done);
        let enable_handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |hr2| {
            let res = if hr2.is_ok() {
                Ok(())
            } else {
                Err(format!("BrowserExtension::Enable failed (hr={hr2:?})"))
            };
            if let Some(cb) = cb_enable.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
            Ok(())
        }));
        // SAFETY: Calls `Enable` on a live `ICoreWebView2BrowserExtension` on the UI STA thread.
        if let Err(e) = unsafe { ext.Enable(enabled, &enable_handler) } {
            if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                cb(Err(format!(
                    "BrowserExtension::Enable COM call failed: {e}"
                )));
            }
        }
        Ok(())
    }));

    // SAFETY: Queries installed extensions on a live `ICoreWebView2Profile7` on the UI STA thread.
    if let Err(e) = unsafe { profile7.GetBrowserExtensions(&handler) } {
        finish(Err(format!("GetBrowserExtensions COM call failed: {e}")));
    }
}

/// Enables or disables a loaded extension on `profile` via `ICoreWebView2BrowserExtension::Enable`.
#[allow(dead_code)]
pub fn set_browser_extension_enabled_on_profile<F>(
    profile: &ICoreWebView2Profile,
    extension_id: &str,
    enabled: bool,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    set_browser_extension_enabled_on_profile_matching(
        profile,
        extension_id,
        None,
        enabled,
        on_done,
    );
}

/// Removes a loaded extension from `profile` via `ICoreWebView2BrowserExtension::Remove`,
/// matching by `extension_id` (Chromium 32-char ID) first and optional `fallback_name` second.
pub fn remove_browser_extension_on_profile_matching<F>(
    profile: &ICoreWebView2Profile,
    extension_id: &str,
    fallback_name: Option<&str>,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let finish = |res: Result<(), String>| {
        if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
            cb(res);
        }
    };

    let Ok(profile7) = profile.cast::<ICoreWebView2Profile7>() else {
        finish(Err("ICoreWebView2Profile7 unavailable".to_string()));
        return;
    };

    let target_id = extension_id.to_string();
    let target_name = fallback_name.map(str::to_string);
    let cb_done = std::sync::Arc::clone(&cb_slot);
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
        if hr.is_err() {
            if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                cb(Err(format!("GetBrowserExtensions failed (hr={hr:?})")));
            }
            return Ok(());
        }
        let matched = list
            .as_ref()
            .and_then(|l| find_extension_match(l, &target_id, target_name.as_deref()));
        let Some(ext) = matched else {
            if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                cb(Err(format!("Extension not found: {target_id}")));
            }
            return Ok(());
        };
        let cb_rem = std::sync::Arc::clone(&cb_done);
        let remove_handler = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |hr2| {
            let res = if hr2.is_ok() {
                Ok(())
            } else {
                Err(format!("BrowserExtension::Remove failed (hr={hr2:?})"))
            };
            if let Some(cb) = cb_rem.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
            Ok(())
        }));
        // SAFETY: Calls `Remove` on a live `ICoreWebView2BrowserExtension` on the UI STA thread.
        if let Err(e) = unsafe { ext.Remove(&remove_handler) } {
            if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                cb(Err(format!(
                    "BrowserExtension::Remove COM call failed: {e}"
                )));
            }
        }
        Ok(())
    }));

    // SAFETY: Queries installed extensions on a live `ICoreWebView2Profile7` on the UI STA thread.
    if let Err(e) = unsafe { profile7.GetBrowserExtensions(&handler) } {
        finish(Err(format!("GetBrowserExtensions COM call failed: {e}")));
    }
}

/// Removes a loaded extension from `profile` via `ICoreWebView2BrowserExtension::Remove`.
#[allow(dead_code)]
pub fn remove_browser_extension_on_profile<F>(
    profile: &ICoreWebView2Profile,
    extension_id: &str,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    remove_browser_extension_on_profile_matching(profile, extension_id, None, on_done);
}

pub fn add_browser_extension<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    unpacked_dir: &Path,
    on_done: F,
) where
    F: FnOnce(Result<BrowserExtensionInfo, String>) + Send + 'static,
{
    match profile_from_webview(webview) {
        Ok(profile) => add_browser_extension_on_profile(&profile, unpacked_dir, on_done),
        Err(e) => on_done(Err(e)),
    }
}

#[allow(dead_code)]
pub fn set_browser_extension_enabled<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    extension_id: &str,
    enabled: bool,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    set_browser_extension_enabled_matching(webview, extension_id, None, enabled, on_done);
}

pub fn set_browser_extension_enabled_matching<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    extension_id: &str,
    fallback_name: Option<&str>,
    enabled: bool,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    match profile_from_webview(webview) {
        Ok(profile) => set_browser_extension_enabled_on_profile_matching(
            &profile,
            extension_id,
            fallback_name,
            enabled,
            on_done,
        ),
        Err(e) => on_done(Err(e)),
    }
}

#[allow(dead_code)]
pub fn remove_browser_extension<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    extension_id: &str,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    remove_browser_extension_matching(webview, extension_id, None, on_done);
}

pub fn remove_browser_extension_matching<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    extension_id: &str,
    fallback_name: Option<&str>,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    match profile_from_webview(webview) {
        Ok(profile) => remove_browser_extension_on_profile_matching(
            &profile,
            extension_id,
            fallback_name,
            on_done,
        ),
        Err(e) => on_done(Err(e)),
    }
}
