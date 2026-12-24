use super::super::AsWebViewRef;
use super::PageTranslateApplyItem;
use crate::events::UserEvent;
use crate::translator::TranslateRenderMode;
use aether_core::models::ScreenshotClip;
use serde_json::Value;
use std::path::PathBuf;
use tao::event_loop::EventLoopProxy;

pub fn apply_network_throttle_cdp<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _enabled: bool,
    _download_kbps: u64,
    _upload_kbps: u64,
) -> bool {
    false
}
pub fn collect_garbage_cdp<W: AsWebViewRef + ?Sized>(_webview: &W) -> bool {
    false
}
#[allow(dead_code)]
pub fn clear_origin_storage_cdp<W: AsWebViewRef + ?Sized>(_webview: &W, _origin: &str) -> bool {
    false
}
pub fn clear_origin_storage_cdp_with_done<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _origin: &str,
    on_done: F,
) -> bool
where
    F: FnOnce(bool) + Send + 'static,
{
    on_done(false);
    false
}
pub fn capture_viewport_screenshot_raw_cdp<W: AsWebViewRef + ?Sized, F>(_webview: &W, callback: F)
where
    F: FnOnce(Option<String>) + Send + 'static,
{
    callback(None);
}
pub fn capture_fullpage_screenshot_raw_cdp<W: AsWebViewRef + ?Sized, F>(_webview: &W, callback: F)
where
    F: FnOnce(Option<String>) + Send + 'static,
{
    callback(None);
}
pub fn capture_region_screenshot_raw_cdp<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _clip: ScreenshotClip,
    callback: F,
) where
    F: FnOnce(Option<String>) + Send + 'static,
{
    callback(None);
}
#[allow(clippy::too_many_arguments)]
pub fn extract_page_segments_async<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    tab_id: String,
    job_id: String,
    nav_epoch: u64,
    _secret: String,
    _mode: TranslateRenderMode,
    _incremental: bool,
    proxy: EventLoopProxy<UserEvent>,
) {
    let _ = proxy.send_event(UserEvent::PageTranslateExtracted {
        tab_id,
        job_id,
        nav_epoch,
        payload: Err("Page translation is only supported on Windows".to_string()),
    });
}
pub fn apply_translated_chunk<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _secret: &str,
    _items: &[PageTranslateApplyItem],
    _mode: TranslateRenderMode,
) {
}
pub fn set_page_translate_mode<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _secret: &str,
    _mode: TranslateRenderMode,
) {
}
pub fn restore_page_translation<W: AsWebViewRef + ?Sized>(_webview: &W, _secret: &str) {}
#[allow(clippy::too_many_arguments)]
pub fn extract_translatable_nodes_async<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    tab_id: String,
    _target_lang: String,
    ipc_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
}
pub fn extract_work_dom_async<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    tab_id: String,
    request_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    let _ = proxy.send_event(UserEvent::WorkTabDomExtracted {
        tab_id,
        request_id,
        texts: Vec::new(),
        links: Vec::new(),
    });
}
#[allow(dead_code)]
pub fn print_to_pdf_with_done<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _download_dir: PathBuf,
    on_done: F,
) where
    F: FnOnce(Result<PathBuf, String>) + Send + 'static,
{
    on_done(Err("PrintToPdf is only supported on Windows".to_string()));
}
pub fn print_to_pdf_async<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _download_dir: PathBuf,
    ipc_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    let _ = proxy.send_event(UserEvent::ResolveIpc {
        id: ipc_id,
        ok: false,
        payload: Value::String("PrintToPdf is only supported on Windows".to_string()),
    });
}
pub fn find_in_page<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _tab_id: String,
    _query: &str,
    _forward: bool,
    _match_case: bool,
    _find_next: bool,
    _proxy: EventLoopProxy<UserEvent>,
) {
}
pub fn stop_find<W: AsWebViewRef + ?Sized>(_webview: &W) {}
#[allow(dead_code)]
pub fn capture_screenshot_with_done_opt<W: AsWebViewRef + ?Sized, F>(
    _webview: &W,
    _save_to_disk: bool,
    on_done: F,
) where
    F: FnOnce(Result<(PathBuf, String, u32, u32), String>) + Send + 'static,
{
    on_done(Err(
        "CapturePreview is only supported on Windows".to_string()
    ));
}
#[allow(dead_code)]
pub fn capture_screenshot_with_done<W: AsWebViewRef + ?Sized, F>(_webview: &W, on_done: F)
where
    F: FnOnce(Result<(PathBuf, String, u32, u32), String>) + Send + 'static,
{
    capture_screenshot_with_done_opt(_webview, true, on_done);
}
pub fn capture_screenshot_async_opt<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    ipc_id: String,
    _save_to_disk: bool,
    proxy: EventLoopProxy<UserEvent>,
) {
    let _ = proxy.send_event(UserEvent::ResolveIpc {
        id: ipc_id,
        ok: false,
        payload: Value::String("CapturePreview is only supported on Windows".to_string()),
    });
}
#[allow(dead_code)]
pub fn capture_screenshot_async<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    ipc_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    capture_screenshot_async_opt(_webview, ipc_id, true, proxy);
}
pub fn extract_reader_content_async<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _tab_id: String,
    _url: String,
    ipc_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    let _ = proxy.send_event(UserEvent::ResolveIpc {
        id: ipc_id,
        ok: false,
        payload: Value::String("Reader extraction unavailable".to_string()),
    });
}
