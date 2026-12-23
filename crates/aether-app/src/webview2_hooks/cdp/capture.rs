use super::super::AsWebViewRef;
use super::{build_cdp_capture_screenshot_params, parse_png_dimensions};
use crate::events::UserEvent;
use aether_core::models::ScreenshotClip;
use base64::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_7, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
};
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, CapturePreviewCompletedHandler,
    ExecuteScriptCompletedHandler, PrintToPdfCompletedHandler,
};
use windows::core::{w, Interface, HSTRING};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

/// Reads the exact byte payload from an `IStream` using `IStream::Stat().cbSize`
/// (prevents trailing uninitialized `GlobalSize` padding bytes in PNG/JPEG captures).
fn read_exact_istream_bytes(stream: &IStream) -> Vec<u8> {
    // SAFETY: `stream` is a live HGLOBAL-backed COM `IStream` returned by WebView2 `CapturePreview`.
    unsafe {
        let mut stat = STATSTG::default();
        let exact_len = if stream.Stat(&mut stat, STATFLAG_NONAME).is_ok() {
            stat.cbSize as usize
        } else {
            0
        };
        let mut bytes = Vec::new();
        if let Ok(hglobal) = GetHGlobalFromStream(stream) {
            let alloc_size = GlobalSize(hglobal);
            let copy_len = if exact_len > 0 {
                exact_len.min(alloc_size)
            } else {
                alloc_size
            };
            if copy_len > 0 {
                let ptr = GlobalLock(hglobal) as *const u8;
                if !ptr.is_null() {
                    bytes.extend_from_slice(std::slice::from_raw_parts(ptr, copy_len));
                    let _ = GlobalUnlock(hglobal);
                }
            }
        }
        bytes
    }
}

fn capture_screenshot_raw_cdp<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    clip: Option<ScreenshotClip>,
    capture_beyond_viewport: bool,
    callback: F,
) where
    F: FnOnce(Option<String>) + Send + 'static,
{
    let cb_slot = Arc::new(Mutex::new(Some(callback)));
    // SAFETY: Invokes CDP `Page.captureScreenshot` on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(None);
            }
            return;
        };
        let cb_done = cb_slot.clone();
        let handler =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, raw| {
                let payload = hr.is_ok().then_some(raw);
                if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                    cb(payload);
                }
                Ok(())
            }));
        let params_str = build_cdp_capture_screenshot_params(clip, capture_beyond_viewport);
        let params_h = HSTRING::from(params_str);
        if core
            .CallDevToolsProtocolMethod(w!("Page.captureScreenshot"), &params_h, &handler)
            .is_err()
        {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(None);
            }
        }
    }
}

/// Captures a fast viewport-only PNG screenshot via CDP and delivers the raw JSON response string
/// so JSON parsing and base64 decoding happen off the UI STA thread without writing to disk.
pub fn capture_viewport_screenshot_raw_cdp<W: AsWebViewRef + ?Sized, F>(webview: &W, callback: F)
where
    F: FnOnce(Option<String>) + Send + 'static,
{
    capture_screenshot_raw_cdp(webview, None, false, callback);
}

/// Captures a full-page PNG screenshot via CDP and delivers the raw JSON response string so
/// JSON parsing, base64 decoding, and disk writes happen off the UI STA thread.
pub fn capture_fullpage_screenshot_raw_cdp<W: AsWebViewRef + ?Sized, F>(webview: &W, callback: F)
where
    F: FnOnce(Option<String>) + Send + 'static,
{
    capture_screenshot_raw_cdp(webview, None, true, callback);
}

/// Captures a clipped region PNG screenshot via CDP and delivers the raw JSON response string
/// so JSON parsing, base64 decoding, and disk writes happen off the UI STA thread.
pub fn capture_region_screenshot_raw_cdp<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    clip: ScreenshotClip,
    callback: F,
) where
    F: FnOnce(Option<String>) + Send + 'static,
{
    let cb_slot = Arc::new(Mutex::new(Some(callback)));
    // SAFETY: Executes scroll-offset script and CDP `Page.captureScreenshot` on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(None);
            }
            return;
        };
        let core_for_cdp = core.clone();
        let cb_scroll = cb_slot.clone();
        let scroll_handler = ExecuteScriptCompletedHandler::create(Box::new(move |_hr, raw| {
            let val: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            let sx = val.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0).round() as i32;
            let sy = val.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0).round() as i32;
            let page_clip = ScreenshotClip {
                x: (clip.x as i64 + sx as i64).max(0) as u32,
                y: (clip.y as i64 + sy as i64).max(0) as u32,
                width: clip.width,
                height: clip.height,
            };
            let params_str = build_cdp_capture_screenshot_params(Some(page_clip), false);
            let params_h = HSTRING::from(params_str);
            let cb_cdp = cb_scroll.clone();
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, raw| {
                    let payload = hr.is_ok().then_some(raw);
                    if let Some(cb) = cb_cdp.lock().ok().and_then(|mut g| g.take()) {
                        cb(payload);
                    }
                    Ok(())
                }));
            if core_for_cdp
                .CallDevToolsProtocolMethod(w!("Page.captureScreenshot"), &params_h, &handler)
                .is_err()
            {
                if let Some(cb) = cb_scroll.lock().ok().and_then(|mut g| g.take()) {
                    cb(None);
                }
            }
            Ok(())
        }));
        if core
            .ExecuteScript(
                w!("({ x: window.scrollX || window.pageXOffset || 0, y: window.scrollY || window.pageYOffset || 0 })"),
                &scroll_handler,
            )
            .is_err()
        {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(None);
            }
        }
    }
}

pub fn print_to_pdf_with_done<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    download_dir: PathBuf,
    on_done: F,
) where
    F: FnOnce(Result<PathBuf, String>) + Send + 'static,
{
    let slot: std::sync::Arc<std::sync::Mutex<Option<F>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let finish = |slot: &std::sync::Arc<std::sync::Mutex<Option<F>>>,
                  res: Result<PathBuf, String>| {
        if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
            cb(res);
        }
    };

    // SAFETY: Invokes `ICoreWebView2_7::PrintToPdf` on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            finish(&slot, Err("WebView2 CoreWebView2 unavailable".to_string()));
            return;
        };
        let Ok(core7) = core.cast::<ICoreWebView2_7>() else {
            finish(
                &slot,
                Err("WebView2 ICoreWebView2_7 unavailable".to_string()),
            );
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&download_dir) {
            finish(
                &slot,
                Err(format!("Failed to create PDF output directory: {e}")),
            );
            return;
        }
        let pdf_path = download_dir.join(format!(
            "aether-page-{}.pdf",
            aether_core::models::now_millis()
        ));
        let path_str = pdf_path.to_string_lossy().to_string();
        let path_h = HSTRING::from(&path_str);
        let cb_slot = std::sync::Arc::clone(&slot);
        let handler = PrintToPdfCompletedHandler::create(Box::new(move |hr, ok| {
            let res = if hr.is_ok() && ok {
                Ok(pdf_path.clone())
            } else {
                Err(format!("PrintToPdf failed (hr={hr:?}, ok={ok})"))
            };
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
            Ok(())
        }));
        if let Err(e) = core7.PrintToPdf(&path_h, None, &handler) {
            finish(&slot, Err(format!("PrintToPdf COM call failed: {e}")));
        }
    }
}

pub fn print_to_pdf_async<W: AsWebViewRef + ?Sized>(
    webview: &W,
    download_dir: PathBuf,
    ipc_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    print_to_pdf_with_done(webview, download_dir, move |res| {
        if ipc_id.is_empty() {
            if let Ok(path) = res {
                std::thread::spawn(move || {
                    let filename = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "aether-page.pdf".into());
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    let sha = super::super::downloads::compute_file_sha256(&path);
                    let now = aether_core::models::now_millis();
                    let item = aether_core::models::DownloadItem {
                        id: uuid::Uuid::new_v4().to_string(),
                        filename,
                        url: "about:print-to-pdf".into(),
                        save_path: path.to_string_lossy().to_string(),
                        mime_type: "application/pdf".into(),
                        total_bytes: size,
                        received_bytes: size,
                        speed_bytes_per_sec: 0,
                        state: "completed".into(),
                        started_at: now,
                        completed_at: Some(now),
                        sha256: sha,
                        is_dangerous: false,
                        danger_reason: None,
                    };
                    let _ = proxy.send_event(UserEvent::DownloadUpdated {
                        item,
                        tab_id: String::new(),
                        is_private: false,
                    });
                });
            }
            return;
        }
        match res {
            Ok(path) => {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": true,
                        "path": path.to_string_lossy().to_string(),
                    }),
                });
            }
            Err(err) => {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: false,
                    payload: Value::String(err),
                });
            }
        }
    });
}

pub fn capture_screenshot_with_done_opt<W: AsWebViewRef + ?Sized, F>(
    webview: &W,
    save_to_disk: bool,
    on_done: F,
) where
    F: FnOnce(Result<(PathBuf, String, u32, u32), String>) + Send + 'static,
{
    let slot: std::sync::Arc<std::sync::Mutex<Option<F>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let finish = |slot: &std::sync::Arc<std::sync::Mutex<Option<F>>>,
                  res: Result<(PathBuf, String, u32, u32), String>| {
        if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
            cb(res);
        }
    };

    // SAFETY: Allocates an HGLOBAL-backed `IStream` and invokes `ICoreWebView2::CapturePreview` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            finish(&slot, Err("WebView2 CoreWebView2 unavailable".to_string()));
            return;
        };
        let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else {
            finish(
                &slot,
                Err("Failed to allocate screenshot stream".to_string()),
            );
            return;
        };

        let stream_clone = stream.clone();
        let cb_slot = std::sync::Arc::clone(&slot);
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
            if hr.is_err() {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(Err(format!("CapturePreview failed (hr={hr:?})")));
                }
                return Ok(());
            }
            let bytes = read_exact_istream_bytes(&stream_clone);
            if bytes.is_empty() {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(Err("CapturePreview returned empty PNG stream".to_string()));
                }
                return Ok(());
            }
            let slot_bg = std::sync::Arc::clone(&cb_slot);
            std::thread::spawn(move || {
                let file_path = if save_to_disk {
                    let dir = dirs::picture_dir()
                        .or_else(dirs::download_dir)
                        .unwrap_or_else(|| PathBuf::from("."))
                        .join("AetherBrowser");
                    let _ = std::fs::create_dir_all(&dir);
                    let path = dir.join(format!(
                        "aether-screenshot-{}.png",
                        aether_core::models::now_millis()
                    ));
                    let _ = std::fs::write(&path, &bytes);
                    path
                } else {
                    PathBuf::new()
                };
                let (width, height) = parse_png_dimensions(&bytes).unwrap_or((0, 0));
                let data_url = format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                );
                if let Some(cb) = slot_bg.lock().ok().and_then(|mut g| g.take()) {
                    cb(Ok((file_path, data_url, width, height)));
                }
            });
            Ok(())
        }));

        if let Err(e) = core.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &handler,
        ) {
            finish(&slot, Err(format!("CapturePreview COM call failed: {e}")));
        }
    }
}

#[allow(dead_code)]
pub fn capture_screenshot_with_done<W: AsWebViewRef + ?Sized, F>(webview: &W, on_done: F)
where
    F: FnOnce(Result<(PathBuf, String, u32, u32), String>) + Send + 'static,
{
    capture_screenshot_with_done_opt(webview, true, on_done);
}

pub fn capture_screenshot_async_opt<W: AsWebViewRef + ?Sized>(
    webview: &W,
    ipc_id: String,
    save_to_disk: bool,
    proxy: EventLoopProxy<UserEvent>,
) {
    capture_screenshot_with_done_opt(webview, save_to_disk, move |res| match res {
        Ok((file_path, data_url, width, height)) => {
            let saved_path = if save_to_disk {
                file_path.to_string_lossy().to_string()
            } else {
                String::new()
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: json!({
                    "ok": true,
                    "mode": "visible",
                    "savedPath": saved_path,
                    "path": saved_path,
                    "savedToDisk": save_to_disk,
                    "dataUrl": data_url,
                    "width": width,
                    "height": height,
                }),
            });
        }
        Err(err) => {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: false,
                payload: Value::String(err),
            });
        }
    });
}

#[allow(dead_code)]
pub fn capture_screenshot_async<W: AsWebViewRef + ?Sized>(
    webview: &W,
    ipc_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    capture_screenshot_async_opt(webview, ipc_id, true, proxy);
}
