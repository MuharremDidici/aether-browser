//! Native Windows WebView2 COM hooks for:
//! - Global browser keyboard shortcuts (`ICoreWebView2Controller::add_AcceleratorKeyPressed`)
//! - Real network-level Ad/Tracker/Cryptominer blocking (`ICoreWebView2::add_WebResourceRequested`)
//! - Generic + Per-URL Cosmetic CSS, YouTube cleaner & Anti-Fingerprinting (`AddScriptToExecuteOnDocumentCreated` + `add_DOMContentLoaded`)
//! - Real `target="_blank"` / `window.open` (`add_NewWindowRequested`)
//! - Real Navigation History (`add_HistoryChanged`) & Favicon (`ICoreWebView2_15::add_FaviconChanged`)
//! - Real Downloads (`ICoreWebView2_4::add_DownloadStarting` + SHA-256 + pause/resume/cancel)
//! - True OS-level background tab suspension (`ICoreWebView2_3::TrySuspend` / `Resume`)
//! - Per-tab audio muting (`ICoreWebView2_8::SetIsMuted`), native zoom (`SetZoomFactor`),
//!   PNG screenshots (`CapturePreview`), Find-in-Page, and Reader Mode extraction.

use crate::events::UserEvent;
use aether_core::models::{now_millis, DownloadItem};
use aether_shield::ShieldEngine;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use wry::WebView;

const DANGEROUS_EXTENSIONS: &[&str] = &[
    ".exe", ".msi", ".bat", ".cmd", ".ps1", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".wsh", ".scr",
    ".pif", ".com", ".cpl", ".hta", ".jar", ".reg", ".dll", ".sys", ".iso", ".img", ".lnk", ".sh",
];

pub fn inspect_download_safety(filename: &str) -> (bool, Option<String>) {
    let lower = filename.trim().to_ascii_lowercase();
    for ext in DANGEROUS_EXTENSIONS {
        if lower.ends_with(ext) {
            let parts: Vec<&str> = lower.split('.').collect();
            if parts.len() >= 3 {
                return (true, Some(format!("Suspicious double extension ({ext})")));
            }
            return (true, Some(format!("Executable or script file type ({ext})")));
        }
    }
    (false, None)
}

pub fn compute_file_sha256(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn resolve_unique_download_path(dir: &Path, filename: &str) -> PathBuf {
    let safe_name: String = filename
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 => '_',
            other => other,
        })
        .collect();
    let safe_name = if safe_name.is_empty() {
        "download.bin".to_string()
    } else {
        safe_name
    };
    let stem = Path::new(&safe_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = Path::new(&safe_name)
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();

    let mut candidate = dir.join(&safe_name);
    let mut counter = 1u32;
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({counter}){ext}"));
        counter += 1;
    }
    candidate
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use base64::Engine;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2DownloadOperation, ICoreWebView2Environment9, ICoreWebView2Profile2,
        ICoreWebView2Profile3, ICoreWebView2Settings2, ICoreWebView2Settings4, ICoreWebView2_11,
        ICoreWebView2_12, ICoreWebView2_13, ICoreWebView2_15, ICoreWebView2_2, ICoreWebView2_3,
        ICoreWebView2_4, ICoreWebView2_7, ICoreWebView2_8,
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE, COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO,
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
    };
    use webview2_com::{
        take_pwstr, AcceleratorKeyPressedEventHandler,
        AddScriptToExecuteOnDocumentCreatedCompletedHandler, BytesReceivedChangedEventHandler,
        CapturePreviewCompletedHandler, ClearBrowsingDataCompletedHandler,
        ContainsFullScreenElementChangedEventHandler, ContextMenuRequestedEventHandler,
        CustomItemSelectedEventHandler, DOMContentLoadedEventHandler, DownloadStartingEventHandler,
        ExecuteScriptCompletedHandler, FaviconChangedEventHandler, HistoryChangedEventHandler,
        IsDocumentPlayingAudioChangedEventHandler, NavigationStartingEventHandler,
        NewWindowRequestedEventHandler, PrintToPdfCompletedHandler, SourceChangedEventHandler,
        StateChangedEventHandler, StatusBarTextChangedEventHandler, TrySuspendCompletedHandler,
        WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
    };
    use windows::core::{w, Interface, HSTRING, PWSTR};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, GetHGlobalFromStream,
    };
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
    };
    use wry::WebViewExtWindows;

    // UI-thread-local registry of active WebView2 download COM operations for pause/resume/cancel
    thread_local! {
        static DOWNLOAD_OPS: RefCell<HashMap<String, ICoreWebView2DownloadOperation>> = RefCell::new(HashMap::new());
    }

    pub fn pause_download(id: &str) -> bool {
        DOWNLOAD_OPS.with(|map| {
            if let Some(op) = map.borrow().get(id) {
                unsafe { op.Pause().is_ok() }
            } else {
                false
            }
        })
    }

    pub fn resume_download(id: &str) -> bool {
        DOWNLOAD_OPS.with(|map| {
            if let Some(op) = map.borrow().get(id) {
                unsafe { op.Resume().is_ok() }
            } else {
                false
            }
        })
    }

    pub fn cancel_download(id: &str) -> bool {
        DOWNLOAD_OPS.with(|map| {
            if let Some(op) = map.borrow().get(id) {
                unsafe { op.Cancel().is_ok() }
            } else {
                false
            }
        })
    }

    fn resource_context_to_str(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
        if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
            "document"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT {
            "script"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE {
            "image"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET {
            "stylesheet"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST {
            "xhr"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH {
            "fetch"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA {
            "media"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT {
            "font"
        } else {
            "other"
        }
    }

    fn map_accelerator_to_shortcut(
        vk: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Option<(&'static str, bool)> {
        // Returns (shortcut_id, should_swallow_in_webview)
        match (ctrl, shift, alt, vk) {
            // Tabs
            (true, false, false, 0x54) => Some(("tab.new", true)),          // Ctrl+T
            (true, false, false, 0x57) => Some(("tab.close", true)),        // Ctrl+W
            (true, false, false, 0x73) => Some(("tab.close", true)),        // Ctrl+F4
            (true, true, false, 0x54) => Some(("tab.reopen", true)),        // Ctrl+Shift+T
            (true, true, false, 0x41) => Some(("tab.search", true)),        // Ctrl+Shift+A
            (true, true, false, 0x45) => Some(("tab.visual-switcher", true)), // Ctrl+Shift+E
            (true, true, false, 0x43) => Some(("nav.copy-clean-url", true)), // Ctrl+Shift+C
            (false, false, true, 0x5A) => Some(("ui.toggle-zen-mode", true)), // Alt+Z
            (true, true, false, 0x2E) => Some(("privacy.clear-data", true)), // Ctrl+Shift+Delete
            (true, true, false, 0x4E) => Some(("privacy.privateTab", true)), // Ctrl+Shift+N
            (true, false, false, 0x09) => Some(("tab.next", true)),         // Ctrl+Tab
            (true, false, false, 0x22) => Some(("tab.next", true)),         // Ctrl+PageDown
            (true, true, false, 0x09) => Some(("tab.prev", true)),          // Ctrl+Shift+Tab
            (true, false, false, 0x21) => Some(("tab.prev", true)),         // Ctrl+PageUp
            (true, false, false, 0x31) => Some(("tab.index.1", true)),      // Ctrl+1
            (true, false, false, 0x32) => Some(("tab.index.2", true)),      // Ctrl+2
            (true, false, false, 0x33) => Some(("tab.index.3", true)),      // Ctrl+3
            (true, false, false, 0x34) => Some(("tab.index.4", true)),      // Ctrl+4
            (true, false, false, 0x35) => Some(("tab.index.5", true)),      // Ctrl+5
            (true, false, false, 0x36) => Some(("tab.index.6", true)),      // Ctrl+6
            (true, false, false, 0x37) => Some(("tab.index.7", true)),      // Ctrl+7
            (true, false, false, 0x38) => Some(("tab.index.8", true)),      // Ctrl+8
            (true, false, false, 0x39) => Some(("tab.index.9", true)),      // Ctrl+9

            // Navigation & Omnibox
            (true, false, false, 0x4C) => Some(("nav.focusOmnibox", true)), // Ctrl+L
            (false, false, true, 0x44) => Some(("nav.focusOmnibox", true)), // Alt+D
            (false, false, false, 0x75) => Some(("nav.focusOmnibox", true)), // F6
            (true, false, false, 0x4B) => Some(("view.commandPalette", true)), // Ctrl+K
            (true, true, false, 0x50) => Some(("view.commandPalette", true)), // Ctrl+Shift+P
            (true, false, false, 0x52) => Some(("nav.reload", true)),       // Ctrl+R
            (false, false, false, 0x74) => Some(("nav.reload", true)),      // F5
            (true, true, false, 0x52) => Some(("nav.hardReload", true)),    // Ctrl+Shift+R
            (true, false, false, 0x74) => Some(("nav.hardReload", true)),   // Ctrl+F5
            (false, false, true, 0x25) => Some(("nav.back", true)),         // Alt+Left
            (false, false, true, 0x27) => Some(("nav.forward", true)),      // Alt+Right
            (false, false, true, 0x24) => Some(("nav.home", true)),         // Alt+Home
            (false, false, false, 0x1B) => Some(("nav.escape", false)),     // Escape (don't swallow so fullscreen/modals inside pages still work)

            // Tools & Panels
            (true, false, false, 0x46) => Some(("tools.findInPage", true)), // Ctrl+F
            (true, false, false, 0x48) => Some(("tools.history", true)),    // Ctrl+H
            (true, false, false, 0x4A) => Some(("tools.downloads", true)),  // Ctrl+J
            (true, false, false, 0x44) => Some(("tools.bookmark", true)),   // Ctrl+D
            (true, true, false, 0x42) => Some(("view.bookmarksBar", true)), // Ctrl+Shift+B
            (true, false, false, 0xBC) => Some(("view.settings", true)),    // Ctrl+,
            (true, false, false, 0x50) => Some(("tools.print", true)),      // Ctrl+P
            (true, false, false, 0x55) => Some(("tools.viewSource", true)), // Ctrl+U
            (true, false, false, 0xDC) => Some(("view.splitView", true)),   // Ctrl+\
            (false, false, false, 0x7A) => Some(("window.fullscreen", true)), // F11
            (false, false, false, 0x7B) => Some(("tools.devTools", true)),  // F12
            (true, true, false, 0x49) => Some(("tools.devTools", true)),    // Ctrl+Shift+I

            // Zoom
            (true, _, false, 0xBB | 0x6B) => Some(("view.zoomIn", true)),   // Ctrl+= / Ctrl++
            (true, _, false, 0xBD | 0x6D) => Some(("view.zoomOut", true)),  // Ctrl+-
            (true, false, false, 0x30 | 0x60) => Some(("view.zoomReset", true)), // Ctrl+0

            _ => None,
        }
    }

    pub fn attach_accelerator_keys(webview: &WebView, proxy: EventLoopProxy<UserEvent>) {
        unsafe {
            let controller = webview.controller();
            let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_ctrl, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                let _ = args.KeyEventKind(&mut kind);
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }

                let mut vk = 0u32;
                let _ = args.VirtualKey(&mut vk);

                let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;

                if let Some((shortcut_id, swallow)) = map_accelerator_to_shortcut(vk, ctrl, shift, alt)
                {
                    if swallow {
                        let _ = args.SetHandled(true);
                    }
                    let _ = proxy.send_event(UserEvent::ShortcutTriggered(shortcut_id.to_string()));
                }
                Ok(())
            }));
            let mut token = 0i64;
            let _ = controller.add_AcceleratorKeyPressed(&handler, &mut token);
        }
    }

    pub fn suspend_webview(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    let handler = TrySuspendCompletedHandler::create(Box::new(|_hr, _ok| Ok(())));
                    let _ = core3.TrySuspend(&handler);
                }
            }
        }
    }

    pub fn resume_webview(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    let _ = core3.Resume();
                }
            }
        }
    }

    pub fn focus_webview(webview: &WebView) {
        unsafe {
            let _ = webview
                .controller()
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    pub fn set_webview_muted(webview: &WebView, muted: bool) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
                    let _ = core8.SetIsMuted(muted);
                }
            }
        }
    }

    pub fn set_zoom_factor(webview: &WebView, factor: f64) {
        unsafe {
            let _ = webview.controller().SetZoomFactor(factor);
        }
    }

    pub fn open_devtools(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let _ = core.OpenDevToolsWindow();
            }
        }
    }

    pub fn go_back(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let _ = core.GoBack();
            }
        }
    }

    pub fn go_forward(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let _ = core.GoForward();
            }
        }
    }

    pub fn reload(webview: &WebView, ignore_cache: bool) {
        if ignore_cache {
            let _ = webview.evaluate_script("location.reload(true)");
        } else {
            unsafe {
                if let Ok(core) = webview.controller().CoreWebView2() {
                    let _ = core.Reload();
                }
            }
        }
    }

    pub fn stop(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let _ = core.Stop();
            }
        }
    }

    pub fn toggle_pip(webview: &WebView) {
        let _ = webview.evaluate_script(
            "(async()=>{try{const v=document.querySelector('video');if(!v)return;if(document.pictureInPictureElement){await document.exitPictureInPicture();}else{await v.requestPictureInPicture();}}catch(e){}})()",
        );
    }

    pub fn build_site_boost_script(css: &str) -> String {
        let trimmed = css.trim();
        if trimmed.is_empty() {
            "(() => { if (window !== window.top) return; const el = document.getElementById('aether-site-boost'); if (el) el.remove(); })()".to_string()
        } else {
            let css_json = serde_json::to_string(trimmed).unwrap_or_else(|_| "\"\"".into());
            format!(
                "(() => {{ if (window !== window.top) return; try {{ let el = document.getElementById('aether-site-boost'); if (!el) {{ el = document.createElement('style'); el.id = 'aether-site-boost'; (document.head || document.documentElement).appendChild(el); }} el.textContent = {css_json}; }} catch (_) {{}} }})()"
            )
        }
    }

    pub fn apply_site_boost_css(webview: &WebView, css: &str) {
        let script = build_site_boost_script(css);
        let _ = webview.evaluate_script(&script);
    }

    pub fn write_text_to_clipboard(text: &str) -> bool {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        unsafe {
            if OpenClipboard(None).is_err() {
                return false;
            }
            let _ = EmptyClipboard();
            let byte_len = wide.len() * std::mem::size_of::<u16>();
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
                let ptr = GlobalLock(hmem) as *mut u16;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                    let _ = GlobalUnlock(hmem);
                    // CF_UNICODETEXT = 13
                    let _ = SetClipboardData(13, Some(HANDLE(hmem.0)));
                }
            }
            let _ = CloseClipboard();
            true
        }
    }

    pub fn extract_translatable_nodes_async(
        webview: &WebView,
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let script = r#"(() => {
  const SKIP = new Set(['SCRIPT','STYLE','NOSCRIPT','CODE','PRE','TEXTAREA','INPUT','SVG','MATH','KBD']);
  if (!window.__aetherOrigText) window.__aetherOrigText = new WeakMap();
  const nodes = [];
  const texts = [];
  const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
  let n;
  while ((n = walker.nextNode()) && nodes.length < 400) {
    const parent = n.parentElement;
    if (!parent || SKIP.has(parent.tagName)) continue;
    if (parent.closest && parent.closest('script,style,code,pre,textarea,input,svg,[contenteditable="true"]')) continue;
    const orig = window.__aetherOrigText.has(n) ? window.__aetherOrigText.get(n) : (n.nodeValue || '');
    const trimmed = orig.trim();
    if (trimmed.length < 2 || /^[\d\s\p{P}\p{S}]+$/u.test(trimmed)) continue;
    if (!window.__aetherOrigText.has(n)) window.__aetherOrigText.set(n, orig);
    nodes.push(n);
    texts.push(trimmed);
  }
  window.__aetherTransNodes = nodes;
  return texts;
})()"#;

        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({ "ok": false, "count": 0 }),
                });
                return;
            };
            let script_h = HSTRING::from(script);
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_hr, raw| {
                let texts: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
                let _ = proxy.send_event(UserEvent::TranslateDomExtracted {
                    tab_id: tab_id.clone(),
                    target_lang: target_lang.clone(),
                    ipc_id: ipc_id.clone(),
                    texts,
                });
                Ok(())
            }));
            let _ = core.ExecuteScript(&script_h, &handler);
        }
    }

    pub fn apply_translated_nodes(webview: &WebView, translations: &[String]) {
        let arr_json = serde_json::to_string(translations).unwrap_or_else(|_| "[]".into());
        let script = format!(
            r#"(() => {{
  const nodes = window.__aetherTransNodes || [];
  const translated = {arr_json};
  for (let i = 0; i < Math.min(nodes.length, translated.length); i++) {{
    const n = nodes[i];
    const orig = (window.__aetherOrigText && window.__aetherOrigText.get(n)) || n.nodeValue || '';
    const lead = orig.match(/^\s*/)?.[0] || '';
    const trail = orig.match(/\s*$/)?.[0] || '';
    if (translated[i]) n.nodeValue = lead + translated[i] + trail;
  }}
}})()"#
        );
        let _ = webview.evaluate_script(&script);
    }

    pub fn restore_translated_nodes(webview: &WebView) {
        let _ = webview.evaluate_script(
            r#"(() => {
  const nodes = window.__aetherTransNodes || [];
  const origMap = window.__aetherOrigText;
  if (!origMap) return;
  for (const n of nodes) {
    if (origMap.has(n)) n.nodeValue = origMap.get(n);
  }
})()"#,
        );
    }

    pub fn apply_user_agent_preset(webview: &WebView, preset: &str) {
        let ua = match preset {
            "chrome-win" => "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            "chrome-mac" => "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
            "mobile-ios" => "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1",
            _ => return,
        };
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(settings) = core.Settings() {
                    if let Ok(settings2) = settings.cast::<ICoreWebView2Settings2>() {
                        let _ = settings2.SetUserAgent(&HSTRING::from(ua));
                    }
                }
            }
        }
    }

    pub fn clear_webview2_browsing_data(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                    if let Ok(profile) = core13.Profile() {
                        if let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() {
                            let handler = ClearBrowsingDataCompletedHandler::create(Box::new(|_hr| Ok(())));
                            let _ = profile2.ClearBrowsingDataAll(&handler);
                        }
                    }
                }
            }
        }
    }

    pub fn print_to_pdf_async(
        webview: &WebView,
        download_dir: PathBuf,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({ "ok": false, "path": Value::Null }),
                });
                return;
            };
            let Ok(core7) = core.cast::<ICoreWebView2_7>() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({ "ok": false, "path": Value::Null }),
                });
                return;
            };
            let _ = std::fs::create_dir_all(&download_dir);
            let pdf_path = download_dir.join(format!("aether-page-{}.pdf", now_millis()));
            let path_str = pdf_path.to_string_lossy().to_string();
            let path_h = HSTRING::from(&path_str);
            let handler = PrintToPdfCompletedHandler::create(Box::new(move |hr, ok| {
                let success = hr.is_ok() && ok;
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id.clone(),
                    ok: true,
                    payload: json!({
                        "ok": success,
                        "path": if success { Value::String(path_str.clone()) } else { Value::Null },
                    }),
                });
                Ok(())
            }));
            let _ = core7.PrintToPdf(&path_h, None, &handler);
        }
    }

    pub fn find_in_page(
        webview: &WebView,
        tab_id: String,
        query: &str,
        forward: bool,
        match_case: bool,
        find_next: bool,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let q_json = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
        let script = format!(
            r#"(() => {{
  const query = {q_json};
  const forward = {forward};
  const matchCase = {match_case};
  const findNext = {find_next};
  const clearMarks = () => {{
    document.querySelectorAll('mark[data-aether-find="1"]').forEach(m => {{
      const p = m.parentNode;
      if (p) {{ p.replaceChild(document.createTextNode(m.textContent || ''), m); p.normalize(); }}
    }});
  }};
  if (!query) {{ clearMarks(); window.__aetherFind = null; return {{ activeMatchOrdinal: 0, matches: 0 }}; }}
  const state = window.__aetherFind;
  if (!findNext || !state || state.query !== query || state.matchCase !== matchCase) {{
    clearMarks();
    const needle = matchCase ? query : query.toLowerCase();
    const marks = [];
    const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
    const nodes = [];
    let n;
    while ((n = walker.nextNode())) {{
      const tag = n.parentElement?.tagName;
      if (!tag || /^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|INPUT|MARK)$/i.test(tag)) continue;
      if ((matchCase ? n.nodeValue : n.nodeValue.toLowerCase()).includes(needle)) nodes.push(n);
    }}
    for (const node of nodes) {{
      if (marks.length >= 500) break;
      const text = node.nodeValue || '';
      const hay = matchCase ? text : text.toLowerCase();
      let idx = 0, pos;
      const frag = document.createDocumentFragment();
      while ((pos = hay.indexOf(needle, idx)) !== -1 && marks.length < 500) {{
        if (pos > idx) frag.appendChild(document.createTextNode(text.slice(idx, pos)));
        const mark = document.createElement('mark');
        mark.setAttribute('data-aether-find', '1');
        mark.style.cssText = 'background:#f59e0b;color:#000;border-radius:2px;padding:0 1px;';
        mark.textContent = text.slice(pos, pos + query.length);
        frag.appendChild(mark);
        marks.push(mark);
        idx = pos + query.length;
      }}
      if (idx < text.length) frag.appendChild(document.createTextNode(text.slice(idx)));
      node.parentNode?.replaceChild(frag, node);
    }}
    window.__aetherFind = {{ query, matchCase, marks, index: marks.length > 0 ? 0 : -1 }};
  }} else if (state.marks.length > 0) {{
    state.index = forward
      ? (state.index + 1) % state.marks.length
      : (state.index - 1 + state.marks.length) % state.marks.length;
  }}
  const st = window.__aetherFind;
  if (st && st.marks.length > 0 && st.index >= 0) {{
    st.marks.forEach((m, i) => {{
      m.style.background = i === st.index ? '#6366f1' : '#f59e0b';
      m.style.color = i === st.index ? '#fff' : '#000';
    }});
    st.marks[st.index].scrollIntoView({{ behavior: 'smooth', block: 'center' }});
    return {{ activeMatchOrdinal: st.index + 1, matches: st.marks.length }};
  }}
  return {{ activeMatchOrdinal: 0, matches: 0 }};
}})()"#
        );

        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let script_h = HSTRING::from(script);
                let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_hr, raw| {
                    let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                    let active = parsed
                        .get("activeMatchOrdinal")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let matches = parsed
                        .get("matches")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let _ = proxy.send_event(UserEvent::FindInPageResult {
                        tab_id: tab_id.clone(),
                        active_match_ordinal: active,
                        matches,
                    });
                    Ok(())
                }));
                let _ = core.ExecuteScript(&script_h, &handler);
            }
        }
    }

    pub fn stop_find(webview: &WebView) {
        let _ = webview.evaluate_script(
            r#"document.querySelectorAll('mark[data-aether-find="1"]').forEach(m => {
              const p = m.parentNode;
              if (p) { p.replaceChild(document.createTextNode(m.textContent || ''), m); p.normalize(); }
            }); window.__aetherFind = null;"#,
        );
    }

    pub fn capture_overlay_backdrop_async(webview: &WebView, proxy: EventLoopProxy<UserEvent>) {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::OverlayBackdropReady(None));
                return;
            };
            let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else {
                let _ = proxy.send_event(UserEvent::OverlayBackdropReady(None));
                return;
            };
            let stream_clone = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                if hr.is_err() {
                    let _ = proxy.send_event(UserEvent::OverlayBackdropReady(None));
                    return Ok(());
                }
                let mut bytes = Vec::new();
                if let Ok(hglobal) = GetHGlobalFromStream(&stream_clone) {
                    let size = GlobalSize(hglobal);
                    if size > 0 {
                        let ptr = GlobalLock(hglobal) as *const u8;
                        if !ptr.is_null() {
                            bytes.extend_from_slice(std::slice::from_raw_parts(ptr, size));
                            let _ = GlobalUnlock(hglobal);
                        }
                    }
                }
                let data_url = if bytes.is_empty() {
                    None
                } else {
                    Some(format!(
                        "data:image/jpeg;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(&bytes)
                    ))
                };
                let _ = proxy.send_event(UserEvent::OverlayBackdropReady(data_url));
                Ok(())
            }));
            let _ = core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
                &stream,
                &handler,
            );
        }
    }

    pub fn show_selection_translation(webview: &WebView, translated: &str) {
        let txt_json = serde_json::to_string(translated).unwrap_or_else(|_| "\"\"".into());
        let js = format!(
            "window.__aetherShowSelectionTranslation && window.__aetherShowSelectionTranslation({txt_json});"
        );
        let _ = webview.evaluate_script(&js);
    }

    const SELECTION_MINI_TOOLBAR_JS: &str = r#"(() => {
  if (window !== window.top) return;
  if (window.__aetherSelectionInit) return;
  window.__aetherSelectionInit = true;
  let host = null, shadow = null, transBox = null, lastText = '';

  const removePill = () => {
    if (host && host.parentNode) host.parentNode.removeChild(host);
    host = null; shadow = null; transBox = null;
  };

  window.__aetherShowSelectionTranslation = (translated) => {
    if (!transBox) return;
    transBox.style.display = 'block';
    transBox.textContent = translated || '';
  };

  const looksLikeUrl = (s) => /^(https?:\/\/\S+|[a-z0-9-]+(\.[a-z0-9-]+)+(\/\S*)?)$/i.test(s.trim());

  const showPill = () => {
    const active = document.activeElement;
    if (active && (active.tagName === 'INPUT' || active.tagName === 'TEXTAREA' || active.isContentEditable)) {
      removePill(); return;
    }
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) { removePill(); return; }
    const text = sel.toString().trim();
    if (text.length < 2 || text.length > 500) { removePill(); return; }
    const rect = sel.getRangeAt(0).getBoundingClientRect();
    if (!rect || (rect.width === 0 && rect.height === 0)) { removePill(); return; }

    lastText = text;
    removePill();

    host = document.createElement('div');
    host.style.cssText = 'position:fixed;z-index:2147483647;top:0;left:0;pointer-events:none;';
    shadow = host.attachShadow({ mode: 'closed' });

    const top = rect.top > 52 ? rect.top - 42 : rect.bottom + 8;
    const left = Math.max(8, Math.min(window.innerWidth - 280, rect.left + rect.width / 2 - 115));

    const wrap = document.createElement('div');
    wrap.style.cssText = `position:fixed;top:${Math.round(top)}px;left:${Math.round(left)}px;pointer-events:auto;font-family:-apple-system,Segoe UI,Inter,sans-serif;font-size:12px;background:#12151f;color:#e5e7eb;border:1px solid rgba(255,255,255,0.14);border-radius:10px;box-shadow:0 8px 24px rgba(0,0,0,0.45);padding:4px;display:flex;flex-direction:column;gap:4px;max-width:340px;`;

    const row = document.createElement('div');
    row.style.cssText = 'display:flex;align-items:center;gap:2px;';

    const mkBtn = (label, onClick) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = label;
      b.style.cssText = 'background:transparent;color:#e5e7eb;border:none;border-radius:7px;padding:5px 9px;cursor:pointer;font-size:12px;font-weight:500;white-space:nowrap;';
      b.onmouseenter = () => { b.style.background = 'rgba(255,255,255,0.1)'; };
      b.onmouseleave = () => { b.style.background = 'transparent'; };
      b.onmousedown = (e) => { e.preventDefault(); e.stopPropagation(); onClick(b); };
      return b;
    };

    row.appendChild(mkBtn('Copy', (b) => {
      try { navigator.clipboard.writeText(lastText); } catch (_) {}
      if (window.chrome?.webview?.postMessage) {
        window.chrome.webview.postMessage(JSON.stringify({ __aetherSelection: 'copy', text: lastText }));
      }
      b.textContent = '✓';
      setTimeout(removePill, 450);
    }));

    row.appendChild(mkBtn('Search', () => {
      if (window.chrome?.webview?.postMessage) {
        window.chrome.webview.postMessage(JSON.stringify({ __aetherSelection: 'search', text: lastText }));
      }
      removePill();
    }));

    if (looksLikeUrl(lastText)) {
      row.appendChild(mkBtn('Open', () => {
        if (window.chrome?.webview?.postMessage) {
          window.chrome.webview.postMessage(JSON.stringify({ __aetherSelection: 'open', text: lastText }));
        }
        removePill();
      }));
    }

    row.appendChild(mkBtn('Translate', () => {
      if (transBox) {
        transBox.style.display = 'block';
        transBox.textContent = '...';
      }
      if (window.chrome?.webview?.postMessage) {
        window.chrome.webview.postMessage(JSON.stringify({ __aetherSelection: 'translate', text: lastText }));
      }
    }));

    transBox = document.createElement('div');
    transBox.style.cssText = 'display:none;padding:6px 8px;border-top:1px solid rgba(255,255,255,0.1);color:#c7d2fe;font-size:12px;line-height:1.4;max-height:140px;overflow:auto;user-select:text;';

    wrap.appendChild(row);
    wrap.appendChild(transBox);
    shadow.appendChild(wrap);
    document.documentElement.appendChild(host);
  };

  let timer = null;
  const schedule = () => { clearTimeout(timer); timer = setTimeout(showPill, 80); };
  document.addEventListener('mouseup', schedule, true);
  document.addEventListener('keyup', (e) => { if (e.shiftKey) schedule(); }, true);
  document.addEventListener('mousedown', (e) => { if (host && e.target !== host) removePill(); }, true);
  document.addEventListener('scroll', removePill, true);
})();"#;

    pub fn capture_screenshot_async(
        webview: &WebView,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: Value::Null,
                });
                return;
            };
            let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: Value::Null,
                });
                return;
            };

            let stream_clone = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                if hr.is_err() {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id.clone(),
                        ok: true,
                        payload: Value::Null,
                    });
                    return Ok(());
                }
                let mut bytes = Vec::new();
                if let Ok(hglobal) = GetHGlobalFromStream(&stream_clone) {
                    let size = GlobalSize(hglobal);
                    if size > 0 {
                        let ptr = GlobalLock(hglobal) as *const u8;
                        if !ptr.is_null() {
                            bytes.extend_from_slice(std::slice::from_raw_parts(ptr, size));
                            let _ = GlobalUnlock(hglobal);
                        }
                    }
                }
                if bytes.is_empty() {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id.clone(),
                        ok: true,
                        payload: Value::Null,
                    });
                    return Ok(());
                }
                let dir = dirs::picture_dir()
                    .or_else(dirs::download_dir)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("AetherBrowser");
                let _ = std::fs::create_dir_all(&dir);
                let file_path = dir.join(format!("aether-screenshot-{}.png", now_millis()));
                let _ = std::fs::write(&file_path, &bytes);
                let data_url = format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                );
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id.clone(),
                    ok: true,
                    payload: json!({
                        "savedPath": file_path.to_string_lossy().to_string(),
                        "dataUrl": data_url,
                    }),
                });
                Ok(())
            }));

            let _ = core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            );
        }
    }

    pub fn extract_reader_content_async(
        webview: &WebView,
        tab_id: String,
        url: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let script = r#"(() => {
  const title = document.querySelector('h1')?.textContent?.trim() || document.title || '';
  const byline = document.querySelector('meta[name="author"]')?.getAttribute('content')
    || document.querySelector('[rel="author"], .author, .byline')?.textContent?.trim() || '';
  const siteName = document.querySelector('meta[property="og:site_name"]')?.getAttribute('content') || location.hostname;
  const root = document.querySelector('article, main, [role="main"]') || document.body;
  const clone = root.cloneNode(true);
  clone.querySelectorAll('script, style, nav, footer, aside, iframe, form, button, svg, noscript, [aria-hidden="true"]').forEach(el => el.remove());
  const blocks = Array.from(clone.querySelectorAll('h1,h2,h3,h4,p,blockquote,pre,ul,ol,figure'));
  const htmlParts = [];
  const textParts = [];
  for (const el of blocks) {
    const txt = (el.textContent || '').trim();
    if (txt.length < 20 && !/^H[1-4]$/.test(el.tagName)) continue;
    textParts.push(txt);
    const tag = el.tagName.toLowerCase();
    const safe = txt.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
    htmlParts.push('<' + tag + '>' + safe + '</' + tag + '>');
  }
  const textContent = textParts.join('\n\n') || (clone.textContent || '').trim().slice(0, 15000);
  const words = textContent.split(/\s+/).filter(Boolean).length;
  return {
    title,
    byline: byline || undefined,
    siteName,
    excerpt: textParts[0]?.slice(0, 220),
    contentHtml: htmlParts.join('\n') || '<p>' + textContent.replace(/&/g,'&amp;').replace(/</g,'&lt;') + '</p>',
    textContent,
    wordCount: words,
    readingTimeMinutes: Math.max(1, Math.ceil(words / 220))
  };
})()"#;

        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: Value::Null,
                });
                return;
            };
            let script_h = HSTRING::from(script);
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_hr, raw| {
                let mut val: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("tabId".into(), json!(tab_id));
                    obj.insert("url".into(), json!(url));
                }
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id.clone(),
                    ok: true,
                    payload: val,
                });
                Ok(())
            }));
            let _ = core.ExecuteScript(&script_h, &handler);
        }
    }

    pub fn attach_tab_hooks(
        webview: &WebView,
        tab_id: String,
        shield: Arc<Mutex<ShieldEngine>>,
        boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        download_dir: PathBuf,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        attach_accelerator_keys(webview, proxy.clone());

        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return;
            };

            // 0. Configure standard browser WebView2 settings for 100% web & login compatibility
            if let Ok(settings) = core.Settings() {
                let _ = settings.SetAreDefaultScriptDialogsEnabled(true);
                let _ = settings.SetIsWebMessageEnabled(true);
                let _ = settings.SetAreHostObjectsAllowed(false);
                let _ = settings.SetIsBuiltInErrorPageEnabled(true);
                let _ = settings.SetIsStatusBarEnabled(false);
                if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
                    let _ = settings4.SetIsGeneralAutofillEnabled(true);
                    let _ = settings4.SetIsPasswordAutosaveEnabled(true);
                }
            }

            // 0b. Disable WebView2's built-in Tracking Prevention (prevents storage blocks on
            //     WAF/challenge/OAuth flows; Aether Shield handles ad & tracker blocking cleanly)
            if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                if let Ok(profile) = core13.Profile() {
                    if let Ok(profile3) = profile.cast::<ICoreWebView2Profile3>() {
                        let _ = profile3.SetPreferredTrackingPreventionLevel(
                            COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE,
                        );
                    }
                }
            }

            // 1. Generic cosmetic CSS + video ad-skipper + anti-FP before document scripts
            if let Ok(guard) = shield.lock() {
                let cosmetic_js = guard.cosmetic_script("*");
                if !cosmetic_js.is_empty() {
                    let script_h = HSTRING::from(cosmetic_js);
                    let _ = core.AddScriptToExecuteOnDocumentCreated(&script_h, None);
                }
            }

            // 1a. Floating Text Selection Mini-Toolbar (closed Shadow DOM) + WebMessage listener
            {
                let sel_h = HSTRING::from(SELECTION_MINI_TOOLBAR_JS);
                let _ = core.AddScriptToExecuteOnDocumentCreated(&sel_h, None);

                let tab_id_msg = tab_id.clone();
                let proxy_msg = proxy.clone();
                let msg_handler =
                    WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut raw = PWSTR::null();
                        if args.TryGetWebMessageAsString(&mut raw).is_ok() {
                            let s = take_pwstr(raw);
                            if let Ok(val) = serde_json::from_str::<Value>(&s) {
                                if let Some(action) =
                                    val.get("__aetherSelection").and_then(|v| v.as_str())
                                {
                                    let text = val
                                        .get("text")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    if !text.is_empty() {
                                        let _ = proxy_msg.send_event(
                                            UserEvent::SelectionToolbarAction {
                                                tab_id: tab_id_msg.clone(),
                                                action: action.to_string(),
                                                text,
                                            },
                                        );
                                    }
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core.add_WebMessageReceived(&msg_handler, &mut token);
            }

            // 1b. Per-URL document_start scriptlets (uBlock ##+js(json-prune, ...)) + site CSS
            //     Registered on NavigationStarting (replacing previous URL's script ID so it never leaks)
            {
                let shield_nav = shield.clone();
                let prev_script_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
                let nav_handler = NavigationStartingEventHandler::create(Box::new(
                    move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        let mut uri_raw = PWSTR::null();
                        if args.Uri(&mut uri_raw).is_ok() {
                            let uri = take_pwstr(uri_raw);
                            if uri.starts_with("http://") || uri.starts_with("https://") {
                                if let Ok(mut prev) = prev_script_id.lock() {
                                    if let Some(old_id) = prev.take() {
                                        let old_h = HSTRING::from(old_id);
                                        let _ = sender.RemoveScriptToExecuteOnDocumentCreated(&old_h);
                                    }
                                }
                                let site_js = shield_nav
                                    .lock()
                                    .map(|g| g.cosmetic_script(&uri))
                                    .unwrap_or_default();
                                if !site_js.is_empty() {
                                    let h = HSTRING::from(site_js);
                                    let id_store = prev_script_id.clone();
                                    let done =
                                        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                                            Box::new(move |_hr, id_str| {
                                                if !id_str.is_empty() {
                                                    if let Ok(mut prev) = id_store.lock() {
                                                        *prev = Some(id_str);
                                                    }
                                                }
                                                Ok(())
                                            }),
                                        );
                                    let _ = sender.AddScriptToExecuteOnDocumentCreated(&h, &done);
                                }
                            }
                        }
                        Ok(())
                    },
                ));
                let mut token = 0i64;
                let _ = core.add_NavigationStarting(&nav_handler, &mut token);
            }

            // 1c. SPA route-change cosmetic & scriptlet re-injection (e.g. `/` -> `/watch?v=...`)
            {
                let shield_src = shield.clone();
                let src_handler =
                    SourceChangedEventHandler::create(Box::new(move |sender, _args| {
                        let Some(sender) = sender else {
                            return Ok(());
                        };
                        let mut src_raw = PWSTR::null();
                        if sender.Source(&mut src_raw).is_ok() {
                            let current_url = take_pwstr(src_raw);
                            if current_url.starts_with("http://")
                                || current_url.starts_with("https://")
                            {
                                let site_js = shield_src
                                    .lock()
                                    .map(|g| g.cosmetic_script(&current_url))
                                    .unwrap_or_default();
                                if !site_js.is_empty() {
                                    let h = HSTRING::from(site_js);
                                    let _ = sender.ExecuteScript(&h, None);
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core.add_SourceChanged(&src_handler, &mut token);
            }

            // 2. Per-URL site-specific cosmetic CSS + persisted Site Boost CSS on DOMContentLoaded
            if let Ok(core2) = core.cast::<ICoreWebView2_2>() {
                let shield_dom = shield.clone();
                let boosts_dom = boost_css_map.clone();
                let dom_handler =
                    DOMContentLoadedEventHandler::create(Box::new(move |sender, _args| {
                        let Some(sender) = sender else {
                            return Ok(());
                        };
                        let mut src_raw = PWSTR::null();
                        if sender.Source(&mut src_raw).is_ok() {
                            let current_url = take_pwstr(src_raw);
                            if !current_url.is_empty() {
                                if let Ok(guard) = shield_dom.lock() {
                                    let site_js = guard.cosmetic_script(&current_url);
                                    if !site_js.is_empty() {
                                        let h = HSTRING::from(site_js);
                                        let _ = sender.ExecuteScript(&h, None);
                                    }
                                }
                                // Auto-reapply persisted Site Boost CSS for this origin
                                if let Ok(parsed) = url::Url::parse(&current_url) {
                                    let origin = parsed.origin().ascii_serialization();
                                    let boost_css = boosts_dom
                                        .lock()
                                        .ok()
                                        .and_then(|m| m.get(&origin).cloned());
                                    if let Some(css) = boost_css {
                                        if !css.trim().is_empty() {
                                            let boost_js = build_site_boost_script(&css);
                                            let h = HSTRING::from(boost_js);
                                            let _ = sender.ExecuteScript(&h, None);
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

            // 2b. Live Audio Playback State (powers Background Audio Media Pill)
            if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
                let tab_id_aud = tab_id.clone();
                let proxy_aud = proxy.clone();
                let aud_handler = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(
                    move |sender, _args| {
                        if let Some(sender) = sender {
                            if let Ok(c8) = sender.cast::<ICoreWebView2_8>() {
                                let mut playing = windows::core::BOOL(0);
                                if c8.IsDocumentPlayingAudio(&mut playing).is_ok() {
                                    let _ = proxy_aud.send_event(UserEvent::TabAudibleChanged {
                                        tab_id: tab_id_aud.clone(),
                                        is_audible: playing.as_bool(),
                                    });
                                }
                            }
                        }
                        Ok(())
                    },
                ));
                let mut token = 0i64;
                let _ = core8.add_IsDocumentPlayingAudioChanged(&aud_handler, &mut token);
            }

            // 2c. True Edge-to-Edge HTML5 Video Fullscreen (ICoreWebView2::add_ContainsFullScreenElementChanged)
            {
                let tab_id_fs = tab_id.clone();
                let proxy_fs = proxy.clone();
                let fs_handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(
                    move |sender, _args| {
                        if let Some(sender) = sender {
                            let mut is_fs = windows::core::BOOL(0);
                            if sender.ContainsFullScreenElement(&mut is_fs).is_ok() {
                                let _ = proxy_fs.send_event(UserEvent::HtmlFullScreenChanged {
                                    tab_id: tab_id_fs.clone(),
                                    is_fullscreen: is_fs.as_bool(),
                                });
                            }
                        }
                        Ok(())
                    },
                ));
                let mut token = 0i64;
                let _ = core.add_ContainsFullScreenElementChanged(&fs_handler, &mut token);
            }

            // 3. Real Network-Level Ad/Tracker/Cryptominer Blocking (204 before download)
            let _ = core.AddWebResourceRequestedFilter(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            );
            let env = core
                .cast::<ICoreWebView2_2>()
                .ok()
                .and_then(|c2| c2.Environment().ok());

            let tab_id_req = tab_id.clone();
            let shield_req = shield.clone();
            let proxy_req = proxy.clone();
            let req_handler =
                WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let Ok(request) = args.Request() else {
                        return Ok(());
                    };
                    let mut uri_raw = PWSTR::null();
                    if request.Uri(&mut uri_raw).is_err() {
                        return Ok(());
                    }
                    let uri = take_pwstr(uri_raw);

                    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                    let _ = args.ResourceContext(&mut ctx);
                    let res_type = resource_context_to_str(ctx);

                    // Extract accurate source_url from request Referer header (fallback to sender Source)
                    let referer_url = request
                        .Headers()
                        .ok()
                        .and_then(|hdrs| {
                            let mut ref_raw = PWSTR::null();
                            hdrs.GetHeader(w!("Referer"), &mut ref_raw)
                                .ok()
                                .map(|_| take_pwstr(ref_raw))
                        })
                        .filter(|s| !s.is_empty());

                    let source_url = referer_url.unwrap_or_else(|| {
                        sender
                            .and_then(|s| {
                                let mut src_raw = PWSTR::null();
                                s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                            })
                            .unwrap_or_default()
                    });

                    // Never intercept standard protocol/WAF challenge infrastructure paths
                    let uri_lower = uri.to_ascii_lowercase();
                    if uri_lower.contains("/.well-known/") || uri_lower.contains("/cdn-cgi/") {
                        return Ok(());
                    }

                    // 3a. Real Network-Level HTTPS-Only Upgrade (307 Temporary Redirect on insecure http:// document navigations)
                    if res_type == "document" && uri.starts_with("http://") {
                        let should_upgrade = shield_req
                            .lock()
                            .map(|s| s.config().enabled && s.config().https_only)
                            .unwrap_or(false);
                        if should_upgrade {
                            let is_local = url::Url::parse(&uri)
                                .ok()
                                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                                .map(|h| {
                                    h == "localhost"
                                        || h == "127.0.0.1"
                                        || h == "::1"
                                        || h == "[::1]"
                                        || h.ends_with(".local")
                                })
                                .unwrap_or(true);
                            if !is_local {
                                if let Some(ref env) = env {
                                    let upgraded = format!("https://{}", &uri[7..]);
                                    let headers_h = HSTRING::from(format!(
                                        "Location: {upgraded}\r\nCache-Control: no-store"
                                    ));
                                    if let Ok(resp) = env.CreateWebResourceResponse(
                                        None,
                                        307,
                                        w!("Temporary Redirect"),
                                        &headers_h,
                                    ) {
                                        let _ = args.SetResponse(&resp);
                                        let _ = proxy_req.send_event(UserEvent::ShieldStatsChanged);
                                        return Ok(());
                                    }
                                }
                            }
                        }
                    }

                    // 3b. Network-Level Ad/Tracker/Cryptominer Blocking (204 before download)
                    let decision = shield_req
                        .lock()
                        .ok()
                        .map(|mut s| s.should_block(&uri, res_type, &source_url, Some(&tab_id_req)));

                    if let Some(dec) = decision {
                        if dec.blocked {
                            if let Some(ref env) = env {
                                if let Ok(resp) = env.CreateWebResourceResponse(
                                    None,
                                    204,
                                    w!("No Content"),
                                    w!("Access-Control-Allow-Origin: *\r\nX-Aether-Shield: blocked\r\nCache-Control: no-store"),
                                ) {
                                    let _ = args.SetResponse(&resp);
                                }
                            }
                            let _ = proxy_req.send_event(UserEvent::ShieldBlockedRequest {
                                tab_id: tab_id_req.clone(),
                                url: uri,
                                resource_type: res_type.to_string(),
                                category: dec.category.unwrap_or_else(|| "ad".to_string()),
                                rule_matched: dec.rule.unwrap_or_else(|| "filter".to_string()),
                                timestamp: now_millis(),
                            });
                            let _ = proxy_req.send_event(UserEvent::ShieldStatsChanged);
                        }
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            let _ = core.add_WebResourceRequested(&req_handler, &mut token);

            // 4. Standard Web Platform popup vs tab routing:
            //    Popups with explicit WindowFeatures geometry (window.open(..., "width=...,height=..."))
            //    stay as native child popups with window.opener + shared session cookies intact;
            //    standard target="_blank" links open cleanly in a new Aether tab.
            let tab_id_nw = tab_id.clone();
            let proxy_nw = proxy.clone();
            let nw_handler =
                NewWindowRequestedEventHandler::create(Box::new(move |_sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut uri_raw = PWSTR::null();
                    if args.Uri(&mut uri_raw).is_ok() {
                        let url = take_pwstr(uri_raw);
                        if !url.is_empty() {
                            let mut is_popup = false;
                            if let Ok(features) = args.WindowFeatures() {
                                let mut has_size = windows::core::BOOL(0);
                                let mut has_pos = windows::core::BOOL(0);
                                let _ = features.HasSize(&mut has_size);
                                let _ = features.HasPosition(&mut has_pos);
                                is_popup = has_size.as_bool() || has_pos.as_bool();
                            }

                            if is_popup {
                                let _ = args.SetHandled(false);
                                return Ok(());
                            }

                            let _ = args.SetHandled(true);
                            let _ = proxy_nw.send_event(UserEvent::OpenNewTab {
                                url,
                                source_tab_id: tab_id_nw.clone(),
                            });
                        }
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            let _ = core.add_NewWindowRequested(&nw_handler, &mut token);

            // 5. Real Back/Forward history state sync
            let tab_id_hist = tab_id.clone();
            let proxy_hist = proxy.clone();
            let hist_handler = HistoryChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(sender) = sender {
                    let mut back = windows::core::BOOL(0);
                    let mut fwd = windows::core::BOOL(0);
                    let _ = sender.CanGoBack(&mut back);
                    let _ = sender.CanGoForward(&mut fwd);
                    let _ = proxy_hist.send_event(UserEvent::TabHistoryChanged {
                        tab_id: tab_id_hist.clone(),
                        can_go_back: back.as_bool(),
                        can_go_forward: fwd.as_bool(),
                    });
                }
                Ok(())
            }));
            let mut token = 0i64;
            let _ = core.add_HistoryChanged(&hist_handler, &mut token);

            // 5b. Real Bottom-Left Link Hover Status Bar Text (ICoreWebView2_12)
            if let Ok(core12) = core.cast::<ICoreWebView2_12>() {
                let proxy_status = proxy.clone();
                let status_handler =
                    StatusBarTextChangedEventHandler::create(Box::new(move |sender, _args| {
                        if let Some(sender) = sender {
                            if let Ok(c12) = sender.cast::<ICoreWebView2_12>() {
                                let mut text_raw = PWSTR::null();
                                if c12.StatusBarText(&mut text_raw).is_ok() {
                                    let text = take_pwstr(text_raw);
                                    let _ =
                                        proxy_status.send_event(UserEvent::StatusBarTextChanged(text));
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core12.add_StatusBarTextChanged(&status_handler, &mut token);
            }

            // 5c. Native Enriched Right-Click Context Menu — ZERO White Screen!
            //     Keeps WebView2's native hardware-accelerated menu (live video stays playing behind it)
            //     and inserts Aether-specific commands directly into `args.MenuItems()`.
            if let Ok(core11) = core.cast::<ICoreWebView2_11>() {
                let tab_id_ctx = tab_id.clone();
                let proxy_ctx = proxy.clone();
                let ctx_handler =
                    ContextMenuRequestedEventHandler::create(Box::new(move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        let Ok(core2) = sender.cast::<ICoreWebView2_2>() else {
                            return Ok(());
                        };
                        let Ok(env) = core2.Environment() else {
                            return Ok(());
                        };
                        let Ok(env9) = env.cast::<ICoreWebView2Environment9>() else {
                            return Ok(());
                        };
                        let Ok(menu_items) = args.MenuItems() else {
                            return Ok(());
                        };

                        let mut link_uri: Option<String> = None;
                        let mut selection_text: Option<String> = None;
                        let mut is_video = false;

                        if let Ok(target) = args.ContextMenuTarget() {
                            let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE;
                            if target.Kind(&mut kind).is_ok() {
                                is_video = kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO;
                            }
                            let mut has_link = windows::core::BOOL(0);
                            if target.HasLinkUri(&mut has_link).is_ok() && has_link.as_bool() {
                                let mut raw = PWSTR::null();
                                if target.LinkUri(&mut raw).is_ok() {
                                    let s = take_pwstr(raw);
                                    if !s.is_empty() {
                                        link_uri = Some(s);
                                    }
                                }
                            }
                            let mut has_sel = windows::core::BOOL(0);
                            if target.HasSelection(&mut has_sel).is_ok() && has_sel.as_bool() {
                                let mut raw = PWSTR::null();
                                if target.SelectionText(&mut raw).is_ok() {
                                    let s = take_pwstr(raw);
                                    if !s.trim().is_empty() {
                                        selection_text = Some(s);
                                    }
                                }
                            }
                        }

                        let add_cmd = |idx: &mut u32,
                                       label: &str,
                                       action: &'static str,
                                       payload: String| {
                            let label_h = HSTRING::from(label);
                            if let Ok(item) = env9.CreateContextMenuItem(
                                &label_h,
                                None,
                                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                            ) {
                                let tid = tab_id_ctx.clone();
                                let prx = proxy_ctx.clone();
                                let handler =
                                    CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                                        let _ = prx.send_event(UserEvent::NativeContextAction {
                                            tab_id: tid.clone(),
                                            action: action.to_string(),
                                            payload: payload.clone(),
                                        });
                                        Ok(())
                                    }));
                                let mut tok = 0i64;
                                let _ = item.add_CustomItemSelected(&handler, &mut tok);
                                if menu_items.InsertValueAtIndex(*idx, &item).is_ok() {
                                    *idx += 1;
                                }
                            }
                        };

                        let add_sep = |idx: &mut u32| {
                            if let Ok(sep) = env9.CreateContextMenuItem(
                                &HSTRING::new(),
                                None,
                                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
                            ) {
                                if menu_items.InsertValueAtIndex(*idx, &sep).is_ok() {
                                    *idx += 1;
                                }
                            }
                        };

                        let mut top_idx = 0u32;
                        if let Some(ref link) = link_uri {
                            add_cmd(&mut top_idx, "Open link in Split View", "open-link-split", link.clone());
                            add_cmd(&mut top_idx, "Open link in Private tab", "open-link-private", link.clone());
                            add_cmd(&mut top_idx, "Save link to Reading List", "save-reading-list", link.clone());
                            add_sep(&mut top_idx);
                        }
                        if let Some(ref sel) = selection_text {
                            add_cmd(&mut top_idx, "Search in new tab", "search-selection", sel.clone());
                            add_cmd(&mut top_idx, "Translate selection", "translate-selection", sel.clone());
                            add_sep(&mut top_idx);
                        }
                        if is_video {
                            add_cmd(&mut top_idx, "Picture-in-Picture", "pip", String::new());
                            add_sep(&mut top_idx);
                        }

                        // Append Aether page utilities at the bottom of the native menu
                        let mut end_idx = 0u32;
                        let _ = menu_items.Count(&mut end_idx);
                        add_sep(&mut end_idx);
                        add_cmd(&mut end_idx, "Translate page", "translate-page", String::new());
                        add_cmd(&mut end_idx, "Save as PDF", "save-pdf", String::new());
                        add_cmd(&mut end_idx, "Take Screenshot", "screenshot", String::new());

                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core11.add_ContextMenuRequested(&ctx_handler, &mut token);
            }

            // 6. Real Favicon sync (ICoreWebView2_15)
            if let Ok(core15) = core.cast::<ICoreWebView2_15>() {
                let tab_id_fav = tab_id.clone();
                let proxy_fav = proxy.clone();
                let fav_handler =
                    FaviconChangedEventHandler::create(Box::new(move |sender, _args| {
                        if let Some(sender) = sender {
                            if let Ok(c15) = sender.cast::<ICoreWebView2_15>() {
                                let mut uri_raw = PWSTR::null();
                                if c15.FaviconUri(&mut uri_raw).is_ok() {
                                    let favicon = take_pwstr(uri_raw);
                                    if !favicon.is_empty() {
                                        let _ = proxy_fav.send_event(UserEvent::TabFaviconChanged {
                                            tab_id: tab_id_fav.clone(),
                                            favicon,
                                        });
                                    }
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core15.add_FaviconChanged(&fav_handler, &mut token);
            }

            // 7. Real Downloads (ICoreWebView2_4::add_DownloadStarting)
            if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
                let proxy_dl = proxy.clone();
                let dl_handler =
                    DownloadStartingEventHandler::create(Box::new(move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let Ok(op) = args.DownloadOperation() else {
                            return Ok(());
                        };

                        // Suppress default Edge download bar
                        let _ = args.SetHandled(true);

                        let mut url_raw = PWSTR::null();
                        let dl_url = if op.Uri(&mut url_raw).is_ok() {
                            take_pwstr(url_raw)
                        } else {
                            String::new()
                        };
                        let mut mime_raw = PWSTR::null();
                        let mime_type = if op.MimeType(&mut mime_raw).is_ok() {
                            take_pwstr(mime_raw)
                        } else {
                            "application/octet-stream".into()
                        };
                        let mut default_path_raw = PWSTR::null();
                        let default_path = if args.ResultFilePath(&mut default_path_raw).is_ok() {
                            take_pwstr(default_path_raw)
                        } else {
                            String::new()
                        };

                        let filename = Path::new(&default_path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("download.bin")
                            .to_string();

                        let _ = std::fs::create_dir_all(&download_dir);
                        let target_path = resolve_unique_download_path(&download_dir, &filename);
                        let target_h = HSTRING::from(target_path.to_string_lossy().as_ref());
                        let _ = args.SetResultFilePath(&target_h);

                        let mut total_bytes = 0i64;
                        let _ = op.TotalBytesToReceive(&mut total_bytes);
                        let (is_dangerous, danger_reason) = inspect_download_safety(&filename);

                        let id = uuid::Uuid::new_v4().to_string();
                        let item = Arc::new(Mutex::new(DownloadItem {
                            id: id.clone(),
                            filename,
                            url: dl_url,
                            save_path: target_path.to_string_lossy().to_string(),
                            mime_type,
                            total_bytes: total_bytes.max(0) as u64,
                            received_bytes: 0,
                            speed_bytes_per_sec: 0,
                            state: "progressing".into(),
                            started_at: now_millis(),
                            completed_at: None,
                            sha256: None,
                            is_dangerous,
                            danger_reason,
                        }));

                        DOWNLOAD_OPS.with(|m| {
                            m.borrow_mut().insert(id.clone(), op.clone());
                        });
                        if let Ok(g) = item.lock() {
                            let _ = proxy_dl.send_event(UserEvent::DownloadUpdated(g.clone()));
                        }

                        // Bytes received progress handler
                        let item_bytes = item.clone();
                        let proxy_bytes = proxy_dl.clone();
                        let last_sample = Arc::new(Mutex::new((0u64, now_millis())));
                        let bytes_handler =
                            BytesReceivedChangedEventHandler::create(Box::new(move |op_opt, _| {
                                if let Some(op) = op_opt {
                                    let mut rec = 0i64;
                                    let mut tot = 0i64;
                                    let _ = op.BytesReceived(&mut rec);
                                    let _ = op.TotalBytesToReceive(&mut tot);
                                    let now = now_millis();
                                    let rec_u = rec.max(0) as u64;
                                    let speed = last_sample
                                        .lock()
                                        .map(|mut s| {
                                            let dt = (now.saturating_sub(s.1)).max(100) as f64 / 1000.0;
                                            let spd = (rec_u.saturating_sub(s.0) as f64 / dt) as u64;
                                            *s = (rec_u, now);
                                            spd
                                        })
                                        .unwrap_or(0);
                                    if let Ok(mut g) = item_bytes.lock() {
                                        g.received_bytes = rec_u;
                                        if tot > 0 {
                                            g.total_bytes = tot as u64;
                                        }
                                        g.speed_bytes_per_sec = speed;
                                        let _ = proxy_bytes
                                            .send_event(UserEvent::DownloadUpdated(g.clone()));
                                    }
                                }
                                Ok(())
                            }));
                        let mut token = 0i64;
                        let _ = op.add_BytesReceivedChanged(&bytes_handler, &mut token);

                        // State changed handler (completed / interrupted / paused)
                        let item_state = item.clone();
                        let proxy_state = proxy_dl.clone();
                        let id_state = id.clone();
                        let state_handler =
                            StateChangedEventHandler::create(Box::new(move |op_opt, _| {
                                if let Some(op) = op_opt {
                                    let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                                    let _ = op.State(&mut st);
                                    let mut rec = 0i64;
                                    let _ = op.BytesReceived(&mut rec);
                                    if let Ok(mut g) = item_state.lock() {
                                        g.received_bytes = rec.max(0) as u64;
                                        g.speed_bytes_per_sec = 0;
                                        if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                                            g.state = "completed".into();
                                            g.completed_at = Some(now_millis());
                                            let path_for_hash = PathBuf::from(&g.save_path);
                                            let snapshot = g.clone();
                                            let proxy_hash = proxy_state.clone();
                                            DOWNLOAD_OPS.with(|m| {
                                                m.borrow_mut().remove(&id_state);
                                            });
                                            // Compute SHA-256 on background thread so UI never blocks
                                            std::thread::spawn(move || {
                                                let mut done_item = snapshot;
                                                done_item.sha256 =
                                                    compute_file_sha256(&path_for_hash);
                                                let _ = proxy_hash
                                                    .send_event(UserEvent::DownloadUpdated(done_item));
                                            });
                                        } else if st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                                            g.state = "interrupted".into();
                                            g.completed_at = Some(now_millis());
                                            DOWNLOAD_OPS.with(|m| {
                                                m.borrow_mut().remove(&id_state);
                                            });
                                        }
                                        let _ = proxy_state
                                            .send_event(UserEvent::DownloadUpdated(g.clone()));
                                    }
                                }
                                Ok(())
                            }));
                        let mut token = 0i64;
                        let _ = op.add_StateChanged(&state_handler, &mut token);

                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core4.add_DownloadStarting(&dl_handler, &mut token);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;
    pub fn attach_accelerator_keys(_webview: &WebView, _proxy: EventLoopProxy<UserEvent>) {}
    pub fn suspend_webview(_webview: &WebView) {}
    pub fn resume_webview(_webview: &WebView) {}
    pub fn focus_webview(_webview: &WebView) {}
    pub fn set_webview_muted(_webview: &WebView, _muted: bool) {}
    pub fn set_zoom_factor(_webview: &WebView, _factor: f64) {}
    pub fn open_devtools(_webview: &WebView) {}
    pub fn go_back(_webview: &WebView) {}
    pub fn go_forward(_webview: &WebView) {}
    pub fn reload(_webview: &WebView, _ignore_cache: bool) {}
    pub fn stop(_webview: &WebView) {}
    pub fn toggle_pip(_webview: &WebView) {}
    pub fn apply_site_boost_css(_webview: &WebView, _css: &str) {}
    pub fn write_text_to_clipboard(_text: &str) -> bool { false }
    pub fn extract_translatable_nodes_async(
        _webview: &WebView,
        _tab_id: String,
        _target_lang: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!({ "ok": false, "count": 0 }),
        });
    }
    pub fn apply_translated_nodes(_webview: &WebView, _translations: &[String]) {}
    pub fn restore_translated_nodes(_webview: &WebView) {}
    pub fn apply_user_agent_preset(_webview: &WebView, _preset: &str) {}
    pub fn clear_webview2_browsing_data(_webview: &WebView) {}
    pub fn print_to_pdf_async(
        _webview: &WebView,
        _download_dir: PathBuf,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!({ "ok": false, "path": Value::Null }),
        });
    }
    pub fn pause_download(_id: &str) -> bool { false }
    pub fn resume_download(_id: &str) -> bool { false }
    pub fn cancel_download(_id: &str) -> bool { false }
    pub fn find_in_page(
        _webview: &WebView,
        _tab_id: String,
        _query: &str,
        _forward: bool,
        _match_case: bool,
        _find_next: bool,
        _proxy: EventLoopProxy<UserEvent>,
    ) {}
    pub fn stop_find(_webview: &WebView) {}
    pub fn capture_overlay_backdrop_async(_webview: &WebView, proxy: EventLoopProxy<UserEvent>) {
        let _ = proxy.send_event(UserEvent::OverlayBackdropReady(None));
    }
    pub fn show_selection_translation(_webview: &WebView, _translated: &str) {}
    pub fn capture_screenshot_async(_webview: &WebView, ipc_id: String, proxy: EventLoopProxy<UserEvent>) {
        let _ = proxy.send_event(UserEvent::ResolveIpc { id: ipc_id, ok: true, payload: Value::Null });
    }
    pub fn extract_reader_content_async(
        _webview: &WebView,
        _tab_id: String,
        _url: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc { id: ipc_id, ok: true, payload: Value::Null });
    }
    pub fn attach_tab_hooks(
        _webview: &WebView,
        _tab_id: String,
        _shield: Arc<Mutex<ShieldEngine>>,
        _boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        _download_dir: PathBuf,
        _proxy: EventLoopProxy<UserEvent>,
    ) {}
}

pub use imp::{
    apply_site_boost_css, apply_translated_nodes, apply_user_agent_preset, attach_accelerator_keys,
    attach_tab_hooks, cancel_download, capture_overlay_backdrop_async, capture_screenshot_async,
    clear_webview2_browsing_data, extract_reader_content_async, extract_translatable_nodes_async,
    find_in_page, focus_webview, go_back, go_forward, open_devtools, pause_download,
    print_to_pdf_async, reload, restore_translated_nodes, resume_download, resume_webview,
    set_webview_muted, set_zoom_factor, show_selection_translation, stop, stop_find,
    suspend_webview, toggle_pip, write_text_to_clipboard,
};
