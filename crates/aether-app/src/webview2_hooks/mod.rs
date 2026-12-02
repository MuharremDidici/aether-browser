//! Native Windows WebView2 COM hooks for Aether Browser v2:
//! - Hardened WebView2 privacy defaults (Edge autofill/password autosave OFF, Tracking Prevention ON)
//! - Zero-parse `PostWebMessageAsJson` Chrome IPC & CSPRNG-authenticated page WebMessage bridge
//! - Real network-level Ad/Tracker/Cryptominer/Malware/Annoyance blocking (`add_WebResourceRequested`)
//!   with accurate main-frame vs iframe (`subdocument`) detection, `$redirect` surrogates,
//!   `Sec-GPC: 1` header injection, per-site HTTPS-Only upgrades, and zero fingerprinting header oracles
//! - Navigation security gate (`add_NavigationStarting` & `add_NewWindowRequested`):
//!   protocol allowlist, Safe Browsing / IDN homograph warning interstitial, tracking param stripping,
//!   and user-initiated popup blocking
//! - Real per-site Permissions Manager (`add_PermissionRequested`) with interactive deferral prompt registry
//! - Hardened Downloads & Win32 native folder picker (`IFileOpenDialog` `FOS_PICKFOLDERS`)
//! - Exact `IStream::Stat().cbSize` screenshot/backdrop capture + CDP full-page screenshot & origin storage clear
//! - Opera GX+ CDP Network Limiter (`apply_network_throttle_cdp`), Background Eco Throttling,
//!   `ICoreWebView2_19` Low Memory Target, real WebView2 Process PID enumeration,
//!   Global Media/PiP controller, Chromium/DoH hardening flags builder, and XSS-safe Reader extraction.

pub mod context_menu;
pub mod cutouts;
pub mod downloads;
pub mod ipc_bridge;
pub mod permissions;

use crate::events::UserEvent;
use aether_core::models::ShieldConfig;
use aether_shield::ShieldEngine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use wry::WebView;

pub use cutouts::{
    apply_webview_cutouts, notify_parent_position_changed, sync_webview_to_client_rect,
    OverlayCutoutRect,
};
#[allow(unused_imports)]
pub use downloads::{
    cancel_download, compute_file_sha256, inspect_download_safety, pause_download,
    pick_folder_dialog, resume_download, DownloadSettings,
};
#[allow(unused_imports)]
pub use ipc_bridge::{
    fill_credentials_in_tab, format_ipc_event_json, format_ipc_response_json, post_chrome_event,
    post_chrome_json, show_selection_translation, write_text_to_clipboard,
};
#[allow(unused_imports)]
pub use permissions::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
    PermissionsStore,
};

/// Returns `true` when a subresource request is heavy media/video eligible for Eco `block_heavy_media`.
pub(crate) fn is_heavy_media_request(res_type: &str, uri: &str) -> bool {
    if res_type == "media" {
        return true;
    }
    if !matches!(res_type, "fetch" | "xhr" | "other") {
        return false;
    }
    let path_end = uri.find(['?', '#']).unwrap_or(uri.len());
    let lower = uri[..path_end].to_ascii_lowercase();
    matches!(
        lower.rsplit('.').next(),
        Some("mp4" | "webm" | "m3u8" | "mpd" | "m4s" | "m4v" | "mov" | "mkv" | "avi" | "flv")
    )
}

/// Returns `true` when `raw_url` is an `https://` interactive OAuth / SSO sign-in popup URL
/// whose `window.opener` and cookie flow must stay intact.
pub(crate) fn is_trusted_oauth_popup_url(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();

    match host.as_str() {
        "accounts.google.com"
        | "appleid.apple.com"
        | "login.microsoftonline.com"
        | "login.live.com" => true,
        "github.com" => path.starts_with("/login/oauth") || path.starts_with("/sessions/"),
        "x.com" | "api.x.com" | "twitter.com" | "api.twitter.com" => {
            path.starts_with("/i/oauth") || path.starts_with("/oauth/") || path.starts_with("/i/flow/")
        }
        _ => false,
    }
}

/// Builds Chromium / WebView2 `AdditionalBrowserArguments` for:
/// - DNS-over-HTTPS (Cloudflare / Quad9 / Mullvad / NextDNS / Custom HTTPS template)
/// - WebRTC IP leak protection (`--webrtc-ip-handling-policy=disable_non_proxied_udp`)
/// - Disabling Google Privacy Sandbox (Topics, FLEDGE, Attribution Reporting)
/// - Enabling Partitioned Cookies (CHIPS) & Strict Origin Isolation
/// - Disabling GPU acceleration when `hardware_accel == false` (Ultra-Eco mode)
pub fn build_chromium_hardening_args(shield_config: &ShieldConfig, hardware_accel: bool) -> String {
    let mut args: Vec<String> = vec![
        "--webrtc-ip-handling-policy=disable_non_proxied_udp".to_string(),
        "--disable-features=InterestFeedContentSuggestions,Topics,Fledge,PrivacySandboxAdsAPIsOverride,AttributionReporting,BrowsingTopics,InterestGroupStorage,AdInterestGroupAPI,FencedFrames".to_string(),
        "--enable-features=PartitionedCookies,StrictOriginIsolation".to_string(),
    ];

    if shield_config.enabled && shield_config.doh_enabled {
        let template = match shield_config.doh_provider.trim().to_ascii_lowercase().as_str() {
            "quad9" => Some("https://dns.quad9.net/dns-query"),
            "mullvad" => Some("https://dns.mullvad.net/dns-query"),
            "nextdns" => Some("https://dns.nextdns.io/dns-query"),
            "adguard" => Some("https://dns.adguard-dns.com/dns-query"),
            "custom" => {
                let custom = shield_config.doh_custom_url.trim();
                let valid = !custom.is_empty()
                    && !custom
                        .chars()
                        .any(|c| c.is_whitespace() || c == '"' || c == '\'' || c.is_control())
                    && url::Url::parse(custom)
                        .map(|u| u.scheme() == "https" && u.host_str().is_some())
                        .unwrap_or(false);
                if valid {
                    Some(custom)
                } else {
                    None
                }
            }
            _ => Some("https://cloudflare-dns.com/dns-query"),
        };

        if let Some(tpl) = template {
            args.push(format!("--dns-over-https-templates={tpl}"));
            args.push("--dns-over-https-mode=secure".to_string());
        }
    }

    if !hardware_accel {
        args.push("--disable-gpu".to_string());
        args.push("--disable-gpu-compositing".to_string());
    }

    args.join(" ")
}

pub(crate) fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn build_safe_browsing_warning_html(url: &str, kind: &str, reason: &str) -> String {
    let safe_url = escape_html(url);
    let safe_kind = escape_html(&kind.to_ascii_uppercase());
    let safe_reason = escape_html(reason);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline';" />
<title>Aether Shield — Security Warning</title>
<style>
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center;
    background: #140d12; color: #f3f4f6; font-family: -apple-system, Segoe UI, Inter, sans-serif;
    padding: 24px;
  }}
  .card {{
    max-width: 560px; width: 100%; background: #1e131a; border: 1px solid #ef4444;
    border-radius: 14px; padding: 28px;
  }}
  .badge {{
    display: inline-block; background: rgba(239,68,68,0.18); color: #fca5a5;
    border: 1px solid rgba(239,68,68,0.4); border-radius: 999px;
    padding: 4px 10px; font-size: 11px; font-weight: 700; letter-spacing: 0.06em;
  }}
  h1 {{ margin: 14px 0 10px; font-size: 22px; color: #fecaca; }}
  p {{ margin: 0 0 14px; font-size: 14px; line-height: 1.55; color: #d1d5db; }}
  .url {{
    background: #120b0f; border: 1px solid #3f2431; border-radius: 8px; padding: 10px 12px;
    font-family: Consolas, monospace; font-size: 12px; color: #fca5a5; word-break: break-all;
    margin-bottom: 18px;
  }}
  button {{
    background: #ef4444; color: #fff; border: none; border-radius: 8px;
    padding: 10px 18px; font-size: 13px; font-weight: 600; cursor: pointer;
  }}
  button:hover {{ background: #dc2626; }}
</style>
</head>
<body>
  <div class="card">
    <span class="badge">AETHER SHIELD · {safe_kind} BLOCKED</span>
    <h1>Dangerous site blocked</h1>
    <p>{safe_reason}</p>
    <div class="url">{safe_url}</div>
    <button type="button" onclick="history.back()">Go Back to Safety</button>
  </div>
</body>
</html>"#
    )
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn build_site_boost_script(css: &str) -> String {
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

/// Builds JSON parameters for CDP `Storage.clearDataForOrigin` (forgetful browsing).
pub fn build_clear_origin_storage_cdp_params(origin: &str) -> Option<String> {
    let trimmed = origin.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    let canonical = parsed.origin().ascii_serialization();
    Some(
        json!({
            "origin": canonical,
            "storageTypes": "cookies,local_storage,indexeddb,cache_storage,service_workers"
        })
        .to_string(),
    )
}

/// Builds an idempotent JS snippet that throttles `requestAnimationFrame` and pauses muted/audioless
/// `<video>`/`<audio>` elements when a tab is backgrounded, and restores them when active.
pub fn build_background_eco_throttle_script(
    is_background: bool,
    suspend_audioless_media: bool,
    max_fps: u32,
) -> String {
    let min_interval_ms: u32 = if is_background && max_fps > 0 {
        let clamped = max_fps.clamp(1, 60);
        (1000u32 / clamped).max(16)
    } else {
        0
    };
    format!(
        r#"(() => {{
  try {{
    const isBg = {is_background};
    const suspendMedia = {suspend_audioless_media};
    const minInterval = {min_interval_ms};
    if (!window.__aetherEcoState) {{
      const origRaf = window.requestAnimationFrame.bind(window);
      const origCaf = window.cancelAnimationFrame.bind(window);
      const pending = new Map();
      let nextId = 1;
      const state = {{
        bg: false,
        minInterval: 0,
        lastRun: 0,
        pausedSet: new WeakSet(),
        origRaf,
        origCaf,
      }};
      window.__aetherEcoState = state;
      window.requestAnimationFrame = function(cb) {{
        if (typeof cb !== 'function') return origRaf(cb);
        if (!state.bg || state.minInterval <= 16) {{
          return origRaf(cb);
        }}
        const handle = -(nextId++);
        const now = performance.now();
        const wait = Math.max(0, state.minInterval - (now - state.lastRun));
        const entry = {{ timer: 0, raf: 0 }};
        pending.set(handle, entry);
        entry.timer = setTimeout(() => {{
          entry.timer = 0;
          if (!pending.has(handle)) return;
          entry.raf = origRaf((ts) => {{
            pending.delete(handle);
            state.lastRun = performance.now();
            cb(ts);
          }});
        }}, wait);
        return handle;
      }};
      window.cancelAnimationFrame = function(handle) {{
        const entry = pending.get(handle);
        if (entry) {{
          pending.delete(handle);
          if (entry.timer) clearTimeout(entry.timer);
          if (entry.raf) origCaf(entry.raf);
          return;
        }}
        return origCaf(handle);
      }};
    }}
    const st = window.__aetherEcoState;
    st.bg = isBg;
    st.minInterval = isBg ? minInterval : 0;
    const mediaEls = document.querySelectorAll('video, audio');
    if (isBg && suspendMedia) {{
      mediaEls.forEach((m) => {{
        try {{
          if (m.paused) return;
          const isMutedOrSilent = Boolean(m.muted || m.volume === 0);
          const isAudiolessVideo = m.tagName === 'VIDEO'
            && m.readyState >= 2
            && m.currentTime > 0.25
            && typeof m.webkitAudioDecodedByteCount === 'number'
            && m.webkitAudioDecodedByteCount === 0;
          if (isMutedOrSilent || isAudiolessVideo) {{
            st.pausedSet.add(m);
            m.pause();
          }}
        }} catch (_) {{}}
      }});
    }} else if (!isBg) {{
      mediaEls.forEach((m) => {{
        try {{
          if (st.pausedSet.has(m)) {{
            st.pausedSet.delete(m);
            if (m.paused && m.isConnected) {{
              const p = m.play();
              if (p && typeof p.catch === 'function') p.catch(() => {{}});
            }}
          }}
        }} catch (_) {{}}
      }});
    }}
  }} catch (_) {{}}
}})()"#
    )
}

/// Applies or clears background eco throttling (pausing muted/audioless media and throttling
/// `requestAnimationFrame` to `max_fps`) on a tab `WebView`.
#[allow(dead_code)]
pub fn apply_background_eco_throttle(
    webview: &WebView,
    is_background: bool,
    suspend_audioless_media: bool,
    max_fps: u32,
) {
    let script = build_background_eco_throttle_script(is_background, suspend_audioless_media, max_fps);
    let _ = webview.evaluate_script(&script);
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use base64::Engine;
    use std::cell::RefCell;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment8, ICoreWebView2Profile2, ICoreWebView2Profile3,
        ICoreWebView2Settings2, ICoreWebView2Settings4, ICoreWebView2_12, ICoreWebView2_13,
        ICoreWebView2_15, ICoreWebView2_19, ICoreWebView2_2, ICoreWebView2_3, ICoreWebView2_7,
        ICoreWebView2_8, COREWEBVIEW2_BROWSING_DATA_KINDS,
        COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE,
        COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES,
        COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB,
        COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE,
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
        COREWEBVIEW2_PROCESS_KIND_BROWSER, COREWEBVIEW2_PROCESS_KIND_GPU,
        COREWEBVIEW2_PROCESS_KIND_PPAPI_BROKER, COREWEBVIEW2_PROCESS_KIND_PPAPI_PLUGIN,
        COREWEBVIEW2_PROCESS_KIND_RENDERER, COREWEBVIEW2_PROCESS_KIND_SANDBOX_HELPER,
        COREWEBVIEW2_PROCESS_KIND_UTILITY, COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED,
        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
    };
    use webview2_com::{
        take_pwstr, AcceleratorKeyPressedEventHandler,
        AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        CallDevToolsProtocolMethodCompletedHandler, CapturePreviewCompletedHandler,
        ClearBrowsingDataCompletedHandler, ContainsFullScreenElementChangedEventHandler,
        DOMContentLoadedEventHandler, ExecuteScriptCompletedHandler, FaviconChangedEventHandler,
        FocusChangedEventHandler, HistoryChangedEventHandler,
        IsDocumentPlayingAudioChangedEventHandler, NavigationStartingEventHandler,
        NewWindowRequestedEventHandler, PrintToPdfCompletedHandler, SourceChangedEventHandler,
        StatusBarTextChangedEventHandler, TrySuspendCompletedHandler,
        WebResourceRequestedEventHandler,
    };
    use windows::core::{w, Interface, HSTRING, PWSTR};
    use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, GetHGlobalFromStream,
    };
    use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG};
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
    };
    use wry::WebViewExtWindows;

    thread_local! {
        static TAB_GENERIC_SCRIPTS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    }

    pub fn cleanup_tab_hooks(tab_id: &str) {
        TAB_GENERIC_SCRIPTS.with(|m| {
            m.borrow_mut().remove(tab_id);
        });
        permissions::unregister_tab_context(tab_id);
        permissions::cancel_pending_permissions_for_tab(tab_id);
    }

    /// Reads the exact byte payload from an `IStream` using `IStream::Stat().cbSize`
    /// (prevents trailing uninitialized `GlobalSize` padding bytes in PNG/JPEG captures).
    fn read_exact_istream_bytes(stream: &IStream) -> Vec<u8> {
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

    /// Creates a COM `IStream` owning a copy of `bytes` for serving `$redirect` surrogate responses.
    fn bytes_to_istream(bytes: &[u8]) -> Option<IStream> {
        unsafe {
            if bytes.is_empty() {
                return CreateStreamOnHGlobal(HGLOBAL::default(), true).ok();
            }
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
            let ptr = GlobalLock(hglobal) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(hglobal);
            match CreateStreamOnHGlobal(hglobal, true) {
                Ok(stream) => {
                    // Explicitly clamp stream logical size so GlobalAlloc alignment padding
                    // never appends uninitialized heap bytes to surrogate responses.
                    let _ = stream.SetSize(bytes.len() as u64);
                    Some(stream)
                }
                Err(_) => {
                    let _ = GlobalFree(Some(hglobal));
                    None
                }
            }
        }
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

    pub(super) fn map_accelerator_to_shortcut(
        vk: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Option<(&'static str, bool)> {
        // Returns (shortcut_id, should_swallow_in_webview)
        match (ctrl, shift, alt, vk) {
            // Tabs
            (true, false, false, 0x54) => Some(("tab.new", true)),            // Ctrl+T
            (true, false, false, 0x57) => Some(("tab.close", true)),          // Ctrl+W
            (true, false, false, 0x73) => Some(("tab.close", true)),          // Ctrl+F4
            (true, true, false, 0x54) => Some(("tab.reopen", true)),          // Ctrl+Shift+T
            (true, true, false, 0x41) => Some(("tab.search", true)),          // Ctrl+Shift+A
            (true, true, false, 0x45) => Some(("tab.hibernateAll", true)),    // Ctrl+Shift+E
            (true, true, false, 0x43) => Some(("nav.copy-clean-url", true)),  // Ctrl+Shift+C
            (false, false, true, 0x5A) => Some(("ui.toggle-zen-mode", true)), // Alt+Z
            (true, true, false, 0x2E) => Some(("privacy.clear-data", true)),  // Ctrl+Shift+Delete
            (true, true, false, 0x4E) => Some(("privacy.privateTab", true)),  // Ctrl+Shift+N
            (true, false, false, 0x09) => Some(("tab.next", true)),           // Ctrl+Tab
            (true, false, false, 0x22) => Some(("tab.next", true)),           // Ctrl+PageDown
            (true, true, false, 0x09) => Some(("tab.prev", true)),            // Ctrl+Shift+Tab
            (true, false, false, 0x21) => Some(("tab.prev", true)),           // Ctrl+PageUp
            (true, false, false, 0x31) => Some(("tab.index.1", true)),        // Ctrl+1
            (true, false, false, 0x32) => Some(("tab.index.2", true)),        // Ctrl+2
            (true, false, false, 0x33) => Some(("tab.index.3", true)),        // Ctrl+3
            (true, false, false, 0x34) => Some(("tab.index.4", true)),        // Ctrl+4
            (true, false, false, 0x35) => Some(("tab.index.5", true)),        // Ctrl+5
            (true, false, false, 0x36) => Some(("tab.index.6", true)),        // Ctrl+6
            (true, false, false, 0x37) => Some(("tab.index.7", true)),        // Ctrl+7
            (true, false, false, 0x38) => Some(("tab.index.8", true)),        // Ctrl+8
            (true, false, false, 0x39) => Some(("tab.index.9", true)),        // Ctrl+9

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
            (false, false, false, 0x1B) => Some(("nav.escape", false)),     // Escape

            // Tools, Security & Panels
            (true, false, false, 0x46) => Some(("tools.findInPage", true)), // Ctrl+F
            (true, false, false, 0x48) => Some(("tools.history", true)),    // Ctrl+H
            (true, false, false, 0x4A) => Some(("tools.downloads", true)),  // Ctrl+J
            (true, false, false, 0x44) => Some(("tools.bookmark", true)),   // Ctrl+D
            (true, false, false, 0x42) => Some(("view.sidebar", true)),     // Ctrl+B
            (true, true, false, 0x42) => Some(("view.bookmarksBar", true)), // Ctrl+Shift+B
            (true, true, false, 0x56) => Some(("view.verticalTabs", true)), // Ctrl+Shift+V
            (true, false, true, 0x52) => Some(("tools.readerMode", true)),  // Ctrl+Alt+R
            (true, true, false, 0x53) => Some(("tools.screenshot", true)),  // Ctrl+Shift+S
            (true, true, false, 0x55) => Some(("security.shieldPopover", true)), // Ctrl+Shift+U
            (true, false, false, 0xBC) => Some(("app.settings", true)),     // Ctrl+,
            (true, false, false, 0x50) => Some(("tools.print", true)),      // Ctrl+P
            (true, false, false, 0x55) => Some(("tools.viewSource", true)), // Ctrl+U
            (true, false, false, 0xDC) => Some(("view.splitView", true)),   // Ctrl+\
            (false, false, false, 0x7A) => Some(("window.fullscreen", true)), // F11
            (false, false, false, 0x7B) => Some(("tools.devTools", true)),  // F12
            (true, true, false, 0x49) => Some(("tools.devTools", true)),    // Ctrl+Shift+I

            // Zoom
            (true, _, false, 0xBB | 0x6B) => Some(("view.zoomIn", true)),       // Ctrl+= / Ctrl++
            (true, _, false, 0xBD | 0x6D) => Some(("view.zoomOut", true)),      // Ctrl+-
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

                if let Some((shortcut_id, swallow)) =
                    map_accelerator_to_shortcut(vk, ctrl, shift, alt)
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

    /// Sets WebView2 memory usage target level (`ICoreWebView2_19::SetMemoryUsageTargetLevel`).
    /// Returns `true` if applied, or `false` cleanly on older WebView2 runtimes.
    pub fn set_memory_usage_target_low(webview: &WebView, low: bool) -> bool {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return false;
            };
            let Ok(core19) = core.cast::<ICoreWebView2_19>() else {
                return false;
            };
            let level = if low {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            core19.SetMemoryUsageTargetLevel(level).is_ok()
        }
    }

    /// Returns an opaque identifier for the WebView2 `ICoreWebView2Environment` COM object so
    /// callers can deduplicate `GetProcessInfos()` across tabs sharing one `WebContext`.
    pub fn get_webview_env_key(webview: &WebView) -> Option<usize> {
        unsafe {
            let core = webview.controller().CoreWebView2().ok()?;
            let core2 = core.cast::<ICoreWebView2_2>().ok()?;
            let env = core2.Environment().ok()?;
            Some(env.as_raw() as usize)
        }
    }

    /// Enumerates real Aether-owned WebView2 process PIDs & kinds via `BrowserProcessId()`
    /// and `ICoreWebView2Environment8::GetProcessInfos()`.
    pub fn get_webview_process_pids(webview: &WebView) -> Vec<(u32, String)> {
        let mut out: Vec<(u32, String)> = Vec::new();
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return out;
            };
            let mut browser_pid = 0u32;
            if core.BrowserProcessId(&mut browser_pid).is_ok() && browser_pid > 0 {
                out.push((browser_pid, "browser".to_string()));
            }
            let Ok(core2) = core.cast::<ICoreWebView2_2>() else {
                return out;
            };
            let Ok(env) = core2.Environment() else {
                return out;
            };
            let Ok(env8) = env.cast::<ICoreWebView2Environment8>() else {
                return out;
            };
            let Ok(collection) = env8.GetProcessInfos() else {
                return out;
            };
            let mut count = 0u32;
            if collection.Count(&mut count).is_err() {
                return out;
            }
            for i in 0..count {
                if let Ok(info) = collection.GetValueAtIndex(i) {
                    let mut pid_i32 = 0i32;
                    let mut kind = COREWEBVIEW2_PROCESS_KIND_BROWSER;
                    if info.ProcessId(&mut pid_i32).is_ok() && pid_i32 > 0 {
                        let _ = info.Kind(&mut kind);
                        let kind_str = if kind == COREWEBVIEW2_PROCESS_KIND_GPU {
                            "gpu"
                        } else if kind == COREWEBVIEW2_PROCESS_KIND_RENDERER {
                            "renderer"
                        } else if kind == COREWEBVIEW2_PROCESS_KIND_UTILITY {
                            "utility"
                        } else if kind == COREWEBVIEW2_PROCESS_KIND_SANDBOX_HELPER {
                            "sandbox"
                        } else if kind == COREWEBVIEW2_PROCESS_KIND_PPAPI_PLUGIN
                            || kind == COREWEBVIEW2_PROCESS_KIND_PPAPI_BROKER
                        {
                            "plugin"
                        } else {
                            "browser"
                        };
                        let pid = pid_i32 as u32;
                        if !out.iter().any(|(p, _)| *p == pid) {
                            out.push((pid, kind_str.to_string()));
                        }
                    }
                }
            }
        }
        out
    }

    /// Applies real Opera GX+ per-tab network throttling via Chrome DevTools Protocol
    /// (`Network.enable` + `Network.emulateNetworkConditions`).
    pub fn apply_network_throttle_cdp(
        webview: &WebView,
        enabled: bool,
        download_kbps: u64,
        upload_kbps: u64,
    ) -> bool {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return false;
            };
            let _ = core.CallDevToolsProtocolMethod(w!("Network.enable"), w!("{}"), None);
            let dl_bps: i64 = if enabled && download_kbps > 0 {
                (download_kbps.saturating_mul(1024)) as i64
            } else {
                -1
            };
            let ul_bps: i64 = if enabled && upload_kbps > 0 {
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
    /// via CDP `Storage.clearDataForOrigin` for Forgetful Browsing.
    #[allow(dead_code)]
    pub fn clear_origin_storage_cdp(webview: &WebView, origin: &str) -> bool {
        let Some(params) = build_clear_origin_storage_cdp_params(origin) else {
            return false;
        };
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return false;
            };
            let params_h = HSTRING::from(params);
            core.CallDevToolsProtocolMethod(w!("Storage.clearDataForOrigin"), &params_h, None)
                .is_ok()
        }
    }

    /// Captures a full-page PNG screenshot via CDP `Page.captureScreenshot` (`captureBeyondViewport: true`)
    /// and delivers the decoded PNG bytes to `callback`.
    pub fn capture_fullpage_screenshot_cdp<F>(webview: &WebView, callback: F)
    where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        let cb_slot = Arc::new(Mutex::new(Some(callback)));
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(None);
                }
                return;
            };
            let cb_done = cb_slot.clone();
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, raw| {
                    let bytes = if hr.is_ok() {
                        serde_json::from_str::<Value>(&raw)
                            .ok()
                            .and_then(|v| v.get("data").and_then(|d| d.as_str()).map(String::from))
                            .and_then(|b64| base64::engine::general_purpose::STANDARD.decode(b64).ok())
                    } else {
                        None
                    };
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(bytes);
                    }
                    Ok(())
                }));
            let params = w!(r#"{"format":"png","captureBeyondViewport":true}"#);
            if core
                .CallDevToolsProtocolMethod(w!("Page.captureScreenshot"), params, &handler)
                .is_err()
            {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(None);
                }
            }
        }
    }

    /// Controls HTML5 media playback (`play`, `pause`, `toggle`, `pip`) inside a tab for the Media Hub.
    pub fn control_tab_media(webview: &WebView, action: &str) {
        let script = match action {
            "play" => {
                "(() => { document.querySelectorAll('video,audio').forEach(m => { try { m.play(); } catch (_) {} }); })()"
            }
            "pause" => {
                "(() => { document.querySelectorAll('video,audio').forEach(m => { try { m.pause(); } catch (_) {} }); })()"
            }
            "toggle" => {
                "(() => { const list = Array.from(document.querySelectorAll('video,audio')); const playing = list.some(m => !m.paused); list.forEach(m => { try { if (playing) m.pause(); else m.play(); } catch (_) {} }); })()"
            }
            "pip" => {
                "(async()=>{try{const v=document.querySelector('video');if(!v)return;if(document.pictureInPictureElement){await document.exitPictureInPicture();}else{await v.requestPictureInPicture();}}catch(_){}})()"
            }
            _ => return,
        };
        let _ = webview.evaluate_script(script);
    }

    /// Updates WebView2 Tracking Prevention level on a live WebView2 profile.
    /// Uses `BALANCED` instead of `STRICT` when enabled so cross-domain OAuth/SSO & anti-bot
    /// flows (e.g. X/Twitter, Arkose, Google Sign-In) are not broken while Shield enforces tracker rules.
    pub fn update_tracking_prevention(webview: &WebView, block_third_party_cookies: bool) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                    if let Ok(profile) = core13.Profile() {
                        if let Ok(profile3) = profile.cast::<ICoreWebView2Profile3>() {
                            let level = if !block_third_party_cookies {
                                COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE
                            } else {
                                COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED
                            };
                            let _ = profile3.SetPreferredTrackingPreventionLevel(level);
                        }
                    }
                }
            }
        }
    }

    /// Refreshes the generic `document_start` Shield script on a live tab using a pre-computed
    /// `cosmetic_script("*")` string so bulk updates avoid regenerating rules once per tab.
    pub fn refresh_tab_shield_script_with_js(
        webview: &WebView,
        tab_id: &str,
        cosmetic_js: &str,
    ) {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return;
            };
            let prev_id = TAB_GENERIC_SCRIPTS.with(|m| m.borrow_mut().remove(tab_id));
            if let Some(old_id) = prev_id {
                let _ = core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old_id));
            }
            if !cosmetic_js.is_empty() {
                let tid = tab_id.to_string();
                let done =
                    AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                        move |_hr, id_str| {
                            if !id_str.is_empty() {
                                TAB_GENERIC_SCRIPTS.with(|m| {
                                    m.borrow_mut().insert(tid.clone(), id_str);
                                });
                            }
                            Ok(())
                        },
                    ));
                let _ =
                    core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(cosmetic_js), &done);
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

    pub fn apply_site_boost_css(webview: &WebView, css: &str) {
        let script = build_site_boost_script(css);
        let _ = webview.evaluate_script(&script);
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

    /// Sets User-Agent preset; `"default"` or empty string resets back to WebView2's native UA!
    pub fn apply_user_agent_preset(webview: &WebView, preset: &str) {
        let ua = match preset {
            "default" | "" => "",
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
                            let handler =
                                ClearBrowsingDataCompletedHandler::create(Box::new(|_hr| Ok(())));
                            let _ = profile2.ClearBrowsingDataAll(&handler);
                        }
                    }
                }
            }
        }
    }

    pub fn clear_webview2_browsing_data_granular(
        webview: &WebView,
        cookies: bool,
        cache: bool,
        local_storage: bool,
        range_ms: Option<u64>,
    ) {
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
            return;
        }
        let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(bits);
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                    if let Ok(profile) = core13.Profile() {
                        if let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() {
                            let handler =
                                ClearBrowsingDataCompletedHandler::create(Box::new(|_hr| Ok(())));
                            if let Some(ms) = range_ms.filter(|&v| v > 0) {
                                let end_secs = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs_f64())
                                    .unwrap_or(0.0);
                                let start_secs = (end_secs - (ms as f64 / 1000.0)).max(0.0);
                                let _ = profile2.ClearBrowsingDataInTimeRange(
                                    kinds,
                                    start_secs,
                                    end_secs,
                                    &handler,
                                );
                            } else {
                                let _ = profile2.ClearBrowsingData(kinds, &handler);
                            }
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
            let pdf_path = download_dir.join(format!("aether-page-{}.pdf", aether_core::models::now_millis()));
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
                let bytes = read_exact_istream_bytes(&stream_clone);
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
                let file_path = dir.join(format!(
                    "aether-screenshot-{}.png",
                    aether_core::models::now_millis()
                ));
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

    /// XSS-safe Reader Mode extractor: extracts ONLY structured plain-text `{ tag, text }` blocks
    /// inside page JS and performs all HTML tag allowlisting + escaping in trusted Rust!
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
  if (!root) return { title, byline, siteName, blocks: [], fallbackText: '' };
  const clone = root.cloneNode(true);
  clone.querySelectorAll('script, style, nav, footer, aside, iframe, form, button, svg, noscript, [aria-hidden="true"]').forEach(el => el.remove());
  const nodes = Array.from(clone.querySelectorAll('h1,h2,h3,h4,p,blockquote,pre,li'));
  const blocks = [];
  for (const el of nodes) {
    if (blocks.length >= 600) break;
    const txt = (el.textContent || '').trim();
    if (txt.length < 20 && !/^H[1-4]$/.test(el.tagName)) continue;
    blocks.push({ tag: el.tagName.toLowerCase(), text: txt.slice(0, 8000) });
  }
  const fallbackText = (clone.textContent || '').trim().slice(0, 15000);
  return { title, byline, siteName, blocks, fallbackText };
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
                let val: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                let title = val
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let byline = val
                    .get("byline")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let site_name = val
                    .get("siteName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();

                let mut clean_blocks: Vec<Value> = Vec::new();
                let mut html_parts: Vec<String> = Vec::new();
                let mut text_parts: Vec<String> = Vec::new();

                if let Some(arr) = val.get("blocks").and_then(|v| v.as_array()) {
                    for b in arr.iter().take(600) {
                        let raw_tag = b
                            .get("tag")
                            .and_then(|v| v.as_str())
                            .unwrap_or("p")
                            .to_ascii_lowercase();
                        let safe_tag = match raw_tag.as_str() {
                            "h1" | "h2" | "h3" | "h4" | "p" | "blockquote" | "pre" | "li" => {
                                raw_tag.as_str()
                            }
                            _ => "p",
                        };
                        let text = b
                            .get("text")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if text.is_empty() {
                            continue;
                        }
                        clean_blocks.push(json!({ "tag": safe_tag, "text": text }));
                        text_parts.push(text.to_string());
                        html_parts.push(format!("<{safe_tag}>{}</{safe_tag}>", escape_html(text)));
                    }
                }

                let text_content = if !text_parts.is_empty() {
                    text_parts.join("\n\n")
                } else {
                    val.get("fallbackText")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                let content_html = if !html_parts.is_empty() {
                    html_parts.join("\n")
                } else if !text_content.is_empty() {
                    format!("<p>{}</p>", escape_html(&text_content))
                } else {
                    String::new()
                };
                let words = text_content.split_whitespace().count();
                let excerpt = text_parts
                    .first()
                    .map(|s| s.chars().take(220).collect::<String>());

                let payload = json!({
                    "tabId": tab_id,
                    "url": url,
                    "title": title,
                    "byline": byline,
                    "siteName": site_name,
                    "excerpt": excerpt,
                    "blocks": clean_blocks,
                    "contentHtml": content_html,
                    "textContent": text_content,
                    "wordCount": words,
                    "readingTimeMinutes": (words / 220).max(1),
                });

                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id.clone(),
                    ok: true,
                    payload,
                });
                Ok(())
            }));
            let _ = core.ExecuteScript(&script_h, &handler);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach_tab_hooks(
        webview: &WebView,
        tab_id: String,
        is_private: bool,
        shield: Arc<Mutex<ShieldEngine>>,
        boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        download_settings: Arc<Mutex<DownloadSettings>>,
        block_heavy_media: Arc<AtomicBool>,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        attach_accelerator_keys(webview, proxy.clone());

        unsafe {
            let controller = webview.controller();
            let Ok(core) = controller.CoreWebView2() else {
                return;
            };
            let mut owner_hwnd = HWND::default();
            let _ = controller.ParentWindow(&mut owner_hwnd);

            permissions::register_tab_context(core.as_raw() as usize, tab_id.clone(), proxy.clone());

            // Notify BrowserEngine whenever the user clicks into a live WebView2 tab so any open
            // floating popover / dropdown / context menu closes instantaneously.
            {
                let focus_tab_id = tab_id.clone();
                let focus_proxy = proxy.clone();
                let focus_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
                    let _ = focus_proxy
                        .send_event(UserEvent::TabWebViewFocused(focus_tab_id.clone()));
                    Ok(())
                }));
                let mut token = 0i64;
                let _ = controller.add_GotFocus(&focus_handler, &mut token);
            }

            // 0. Hardened WebView2 privacy & security defaults:
            //    Disable Edge built-in autofill & password autosave so credentials stay in aether-vault!
            if let Ok(settings) = core.Settings() {
                let _ = settings.SetAreDefaultScriptDialogsEnabled(true);
                let _ = settings.SetIsWebMessageEnabled(true);
                let _ = settings.SetAreHostObjectsAllowed(false);
                let _ = settings.SetIsBuiltInErrorPageEnabled(true);
                let _ = settings.SetIsStatusBarEnabled(false);
                if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
                    let _ = settings4.SetIsGeneralAutofillEnabled(false);
                    let _ = settings4.SetIsPasswordAutosaveEnabled(false);
                }
            }

            // 0b & 1. WebView2 Tracking Prevention + generic cosmetic CSS (single lock acquisition)
            let init_shield = shield.lock().ok().map(|guard| {
                let cfg = guard.config();
                let block_3p = cfg.enabled && cfg.block_third_party_cookies;
                let cosmetic_js = guard.cosmetic_script("*");
                (block_3p, cosmetic_js)
            });
            if let Some((block_3p, cosmetic_js)) = init_shield {
                update_tracking_prevention(webview, block_3p);
                refresh_tab_shield_script_with_js(webview, &tab_id, &cosmetic_js);
            }

            // 1a. Per-tab CSPRNG-authenticated Selection Mini-Toolbar & Password Manager WebMessage bridge
            ipc_bridge::attach_page_webmessage_bridge(&core, &tab_id, proxy.clone());

            // Track active top-level navigating URL for accurate main-frame vs iframe detection
            let current_top_url: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));

            // 1b. NavigationStarting Security Gate (single Shield lock acquisition)
            {
                enum NavOutcome {
                    Disallow,
                    Threat {
                        kind: String,
                        reason: String,
                        rule: Option<String>,
                    },
                    Redirect(String),
                    Allow {
                        is_http: bool,
                        site_js: String,
                    },
                }

                let shield_nav = shield.clone();
                let proxy_nav = proxy.clone();
                let tab_id_nav = tab_id.clone();
                let top_url_nav = current_top_url.clone();
                let prev_script_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
                let nav_handler = NavigationStartingEventHandler::create(Box::new(
                    move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        let mut uri_raw = PWSTR::null();
                        if args.Uri(&mut uri_raw).is_err() {
                            return Ok(());
                        }
                        let uri = take_pwstr(uri_raw);
                        if uri.is_empty() || uri.eq_ignore_ascii_case("about:blank") {
                            return Ok(());
                        }

                        let is_http = uri.starts_with("http://") || uri.starts_with("https://");
                        let is_oauth = is_http && super::is_trusted_oauth_popup_url(&uri);

                        let outcome = shield_nav
                            .lock()
                            .map(|mut g| {
                                if !g.is_url_allowed(&uri) {
                                    return NavOutcome::Disallow;
                                }
                                if is_http {
                                    if let Some(t) = g.check_main_frame_threat(&uri) {
                                        return NavOutcome::Threat {
                                            kind: t.kind,
                                            reason: t.reason,
                                            rule: t.rule,
                                        };
                                    }
                                    if !is_oauth && g.config().enabled {
                                        let (clean, stripped) = g.sanitize_url_with_count(&uri);
                                        let upgraded_https = uri.starts_with("http://")
                                            && clean.starts_with("https://");
                                        if (stripped > 0 || upgraded_https)
                                            && clean != uri
                                            && clean != "about:blank"
                                        {
                                            return NavOutcome::Redirect(clean);
                                        }
                                    }
                                    let site_js = g.cosmetic_script(&uri);
                                    return NavOutcome::Allow {
                                        is_http: true,
                                        site_js,
                                    };
                                }
                                NavOutcome::Allow {
                                    is_http: false,
                                    site_js: String::new(),
                                }
                            })
                            .unwrap_or(NavOutcome::Disallow);

                        match outcome {
                            NavOutcome::Disallow => {
                                let _ = args.SetCancel(true);
                            }
                            NavOutcome::Threat { kind, reason, rule } => {
                                let _ = args.SetCancel(true);
                                let warning_html =
                                    build_safe_browsing_warning_html(&uri, &kind, &reason);
                                let _ = sender.NavigateToString(&HSTRING::from(warning_html));
                                let _ = proxy_nav.send_event(UserEvent::ShieldBlockedRequest {
                                    tab_id: tab_id_nav.clone(),
                                    url: uri,
                                    resource_type: "document".to_string(),
                                    category: kind,
                                    rule_matched: rule
                                        .unwrap_or_else(|| "aether:safe-browsing".to_string()),
                                    timestamp: aether_core::models::now_millis(),
                                });
                                let _ = proxy_nav.send_event(UserEvent::ShieldStatsChanged);
                            }
                            NavOutcome::Redirect(clean_url) => {
                                let _ = args.SetCancel(true);
                                let _ = sender.Navigate(&HSTRING::from(clean_url));
                                let _ = proxy_nav.send_event(UserEvent::ShieldStatsChanged);
                            }
                            NavOutcome::Allow { is_http, site_js } => {
                                if is_http {
                                    if let Ok(mut top) = top_url_nav.lock() {
                                        *top = uri;
                                    }
                                    if let Ok(mut prev) = prev_script_id.lock() {
                                        if let Some(old_id) = prev.take() {
                                            let _ = sender.RemoveScriptToExecuteOnDocumentCreated(
                                                &HSTRING::from(old_id),
                                            );
                                        }
                                    }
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
                        }
                        Ok(())
                    },
                ));
                let mut token = 0i64;
                let _ = core.add_NavigationStarting(&nav_handler, &mut token);
            }

            // 1c. SPA route-change cosmetic & scriptlet re-injection
            {
                let shield_src = shield.clone();
                let top_url_src = current_top_url.clone();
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
                                if let Ok(mut top) = top_url_src.lock() {
                                    *top = current_url.clone();
                                }
                                let site_js = shield_src
                                    .lock()
                                    .map(|g| g.cosmetic_script(&current_url))
                                    .unwrap_or_default();
                                if !site_js.is_empty() {
                                    let _ = sender.ExecuteScript(&HSTRING::from(site_js), None);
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
                let boosts_dom = boost_css_map;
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
                                        let _ = sender.ExecuteScript(&HSTRING::from(site_js), None);
                                    }
                                }
                                if let Ok(parsed) = url::Url::parse(&current_url) {
                                    let origin = parsed.origin().ascii_serialization();
                                    let boost_css = boosts_dom
                                        .lock()
                                        .ok()
                                        .and_then(|m| m.get(&origin).cloned());
                                    if let Some(css) = boost_css {
                                        if !css.trim().is_empty() {
                                            let boost_js = build_site_boost_script(&css);
                                            let _ = sender
                                                .ExecuteScript(&HSTRING::from(boost_js), None);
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

            // 2b. Live Audio Playback State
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

            // 2c. True Edge-to-Edge HTML5 Video Fullscreen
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

            // 3. Real Network-Level Shield (Sec-GPC: 1, HTTPS-Only, Iframe Blocking, $redirect Surrogates,
            //    and EcoPolicy::block_heavy_media) — single Shield lock acquisition per request.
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
            let top_url_req = current_top_url;
            let block_heavy_media_req = block_heavy_media;
            let req_handler =
                WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                    enum ReqAction {
                        Allow,
                        HttpsUpgrade,
                        Block(aether_shield::BlockDecision),
                        HeavyMediaBlock,
                    }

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

                    let req_headers = request.Headers().ok();
                    let referer_url = req_headers
                        .as_ref()
                        .and_then(|hdrs| {
                            let mut ref_raw = PWSTR::null();
                            hdrs.GetHeader(w!("Referer"), &mut ref_raw)
                                .ok()
                                .map(|_| take_pwstr(ref_raw))
                        })
                        .filter(|s| !s.is_empty());

                    let sender_source = sender
                        .and_then(|s| {
                            let mut src_raw = PWSTR::null();
                            s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                        })
                        .unwrap_or_default();

                    let nav_top = top_url_req
                        .lock()
                        .map(|s| s.clone())
                        .unwrap_or_default();

                    let uri_no_frag = uri.split('#').next().unwrap_or(&uri);
                    let nav_top_no_frag = nav_top.split('#').next().unwrap_or(&nav_top);
                    let src_no_frag = sender_source.split('#').next().unwrap_or(&sender_source);

                    let is_main_frame = res_type == "document"
                        && ((!nav_top_no_frag.is_empty() && uri_no_frag == nav_top_no_frag)
                            || (referer_url.is_none()
                                && (src_no_frag.is_empty()
                                    || src_no_frag == "about:blank"
                                    || src_no_frag == uri_no_frag)));

                    let source_url = if is_main_frame {
                        uri.clone()
                    } else if !nav_top.is_empty() {
                        nav_top
                    } else if !sender_source.is_empty() && sender_source != "about:blank" {
                        sender_source
                    } else {
                        referer_url.unwrap_or_default()
                    };

                    let is_http = uri.starts_with("http://");
                    let is_http_or_https = is_http || uri.starts_with("https://");
                    let heavy_media_enabled = block_heavy_media_req.load(Ordering::Relaxed);
                    let is_heavy_media = heavy_media_enabled
                        && !is_main_frame
                        && is_heavy_media_request(res_type, &uri);

                    let (send_gpc, action) = shield_req
                        .lock()
                        .ok()
                        .map(|mut s| {
                            let gpc = res_type == "document"
                                && is_http_or_https
                                && s.should_send_gpc_for(&uri);
                            if is_main_frame && is_http && s.is_https_only_for(&uri) {
                                s.record_https_upgrade();
                                return (gpc, ReqAction::HttpsUpgrade);
                            }
                            let dec = s.check_request_with_frame(
                                &uri,
                                res_type,
                                &source_url,
                                Some(&tab_id_req),
                                is_main_frame,
                            );
                            if dec.blocked {
                                return (gpc, ReqAction::Block(dec));
                            }
                            if is_heavy_media
                                && !s.is_whitelisted(&source_url)
                                && !s.is_whitelisted(&uri)
                            {
                                return (gpc, ReqAction::HeavyMediaBlock);
                            }
                            (gpc, ReqAction::Allow)
                        })
                        .unwrap_or((false, ReqAction::Allow));

                    if send_gpc {
                        if let Some(ref hdrs) = req_headers {
                            let _ = hdrs.SetHeader(w!("Sec-GPC"), w!("1"));
                        }
                    }

                    let send_204_blocked = |env_ref: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment| {
                        let req_origin = req_headers
                            .as_ref()
                            .and_then(|hdrs| {
                                let mut orig_raw = PWSTR::null();
                                hdrs.GetHeader(w!("Origin"), &mut orig_raw)
                                    .ok()
                                    .map(|_| take_pwstr(orig_raw))
                            })
                            .filter(|s| {
                                !s.is_empty() && !s.contains('\r') && !s.contains('\n')
                            });
                        let headers_str = if let Some(origin) = req_origin {
                            format!(
                                "Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Credentials: true\r\nCache-Control: no-store"
                            )
                        } else {
                            "Access-Control-Allow-Origin: *\r\nCache-Control: no-store".to_string()
                        };
                        let headers_h = HSTRING::from(headers_str);
                        if let Ok(resp) = env_ref.CreateWebResourceResponse(
                            None,
                            204,
                            w!("No Content"),
                            &headers_h,
                        ) {
                            let _ = args.SetResponse(&resp);
                        }
                    };

                    match action {
                        ReqAction::Allow => {}
                        ReqAction::HttpsUpgrade => {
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
                                }
                            }
                        }
                        ReqAction::HeavyMediaBlock => {
                            if let Some(ref env) = env {
                                send_204_blocked(env);
                            }
                        }
                        ReqAction::Block(dec) => {
                            if let Some(ref env) = env {
                                let mut served_surrogate = false;
                                if let (Some(mime), Some(bytes)) =
                                    (dec.redirect_mime.as_deref(), dec.redirect_bytes())
                                {
                                    if let Some(stream) = bytes_to_istream(&bytes) {
                                        let headers_h = HSTRING::from(format!(
                                            "Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"
                                        ));
                                        if let Ok(resp) = env.CreateWebResourceResponse(
                                            &stream,
                                            200,
                                            w!("OK"),
                                            &headers_h,
                                        ) {
                                            let _ = args.SetResponse(&resp);
                                            served_surrogate = true;
                                        }
                                    }
                                }
                                if !served_surrogate {
                                    send_204_blocked(env);
                                }
                            }
                            let _ = proxy_req.send_event(UserEvent::ShieldBlockedRequest {
                                tab_id: tab_id_req.clone(),
                                url: uri,
                                resource_type: if !is_main_frame && res_type == "document" {
                                    "subdocument".to_string()
                                } else {
                                    res_type.to_string()
                                },
                                category: dec.category.unwrap_or_else(|| "ad".to_string()),
                                rule_matched: dec.rule.unwrap_or_else(|| "filter".to_string()),
                                timestamp: aether_core::models::now_millis(),
                            });
                            let _ = proxy_req.send_event(UserEvent::ShieldStatsChanged);
                        }
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            let _ = core.add_WebResourceRequested(&req_handler, &mut token);

            // 4. Hardened NewWindowRequested: protocol gate + user-initiated popup blocker + tracking strip
            let tab_id_nw = tab_id.clone();
            let proxy_nw = proxy.clone();
            let shield_nw = shield;
            let nw_handler =
                NewWindowRequestedEventHandler::create(Box::new(move |_sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut uri_raw = PWSTR::null();
                    if args.Uri(&mut uri_raw).is_ok() {
                        let raw_url = take_pwstr(uri_raw);
                        if raw_url.is_empty() {
                            return Ok(());
                        }

                        let allowed = shield_nw
                            .lock()
                            .map(|g| g.is_url_allowed(&raw_url))
                            .unwrap_or(false);
                        if !allowed {
                            let _ = args.SetHandled(true);
                            return Ok(());
                        }

                        let popup_threat = shield_nw
                            .lock()
                            .ok()
                            .and_then(|g| g.check_main_frame_threat(&raw_url));
                        if let Some(t) = popup_threat {
                            let _ = args.SetHandled(true);
                            let _ = proxy_nw.send_event(UserEvent::ShieldBlockedRequest {
                                tab_id: tab_id_nw.clone(),
                                url: raw_url,
                                resource_type: "document".to_string(),
                                category: t.kind,
                                rule_matched: t
                                    .rule
                                    .unwrap_or_else(|| "aether:safe-browsing".to_string()),
                                timestamp: aether_core::models::now_millis(),
                            });
                            let _ = proxy_nw.send_event(UserEvent::ShieldStatsChanged);
                            return Ok(());
                        }

                        let is_oauth_popup = super::is_trusted_oauth_popup_url(&raw_url);

                        let mut user_initiated = windows::core::BOOL(0);
                        let _ = args.IsUserInitiated(&mut user_initiated);
                        if !user_initiated.as_bool() && !is_oauth_popup {
                            let block_popup = shield_nw
                                .lock()
                                .map(|mut g| {
                                    if g.config().enabled && g.config().block_popups {
                                        g.record_popup_blocked();
                                        true
                                    } else {
                                        false
                                    }
                                })
                                .unwrap_or(false);
                            if block_popup {
                                let _ = args.SetHandled(true);
                                let _ = proxy_nw.send_event(UserEvent::ShieldStatsChanged);
                                return Ok(());
                            }
                        }

                        let mut is_popup = false;
                        if let Ok(features) = args.WindowFeatures() {
                            let mut has_size = windows::core::BOOL(0);
                            let mut has_pos = windows::core::BOOL(0);
                            let _ = features.HasSize(&mut has_size);
                            let _ = features.HasPosition(&mut has_pos);
                            is_popup = has_size.as_bool() || has_pos.as_bool();
                        }

                        if is_popup
                            || is_oauth_popup
                            || (raw_url.eq_ignore_ascii_case("about:blank")
                                && user_initiated.as_bool())
                        {
                            let _ = args.SetHandled(false);
                            return Ok(());
                        }

                        let clean_url = shield_nw
                            .lock()
                            .map(|mut g| g.sanitize_url(&raw_url))
                            .unwrap_or(raw_url);
                        let _ = args.SetHandled(true);
                        if clean_url != "about:blank" {
                            let _ = proxy_nw.send_event(UserEvent::OpenNewTab {
                                url: clean_url,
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
            let hist_handler =
                HistoryChangedEventHandler::create(Box::new(move |sender, _args| {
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
                                    let _ = proxy_status
                                        .send_event(UserEvent::StatusBarTextChanged(text));
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core12.add_StatusBarTextChanged(&status_handler, &mut token);
            }

            // 5c. Native Enriched Right-Click Context Menu
            context_menu::attach_context_menu_handler(&core, &tab_id, proxy.clone());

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

            // 7. Hardened Downloads
            downloads::attach_download_handler(
                &core,
                owner_hwnd,
                tab_id,
                is_private,
                download_settings,
                proxy,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn cleanup_tab_hooks(tab_id: &str) {
        permissions::cancel_pending_permissions_for_tab(tab_id);
    }
    pub fn attach_accelerator_keys(_webview: &WebView, _proxy: EventLoopProxy<UserEvent>) {}
    pub fn update_tracking_prevention(_webview: &WebView, _block_third_party_cookies: bool) {}
    pub fn refresh_tab_shield_script_with_js(
        _webview: &WebView,
        _tab_id: &str,
        _cosmetic_js: &str,
    ) {
    }
    pub fn suspend_webview(_webview: &WebView) {}
    pub fn resume_webview(_webview: &WebView) {}
    pub fn set_memory_usage_target_low(_webview: &WebView, _low: bool) -> bool {
        false
    }
    pub fn get_webview_env_key(_webview: &WebView) -> Option<usize> {
        None
    }
    pub fn get_webview_process_pids(_webview: &WebView) -> Vec<(u32, String)> {
        Vec::new()
    }
    pub fn apply_network_throttle_cdp(
        _webview: &WebView,
        _enabled: bool,
        _download_kbps: u64,
        _upload_kbps: u64,
    ) -> bool {
        false
    }
    #[allow(dead_code)]
    pub fn clear_origin_storage_cdp(_webview: &WebView, _origin: &str) -> bool {
        false
    }
    pub fn capture_fullpage_screenshot_cdp<F>(_webview: &WebView, callback: F)
    where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        callback(None);
    }
    pub fn control_tab_media(_webview: &WebView, _action: &str) {}
    pub fn focus_webview(_webview: &WebView) {}
    pub fn set_webview_muted(_webview: &WebView, _muted: bool) {}
    pub fn set_zoom_factor(_webview: &WebView, _factor: f64) {}
    pub fn open_devtools(_webview: &WebView) {}
    pub fn go_back(_webview: &WebView) {}
    pub fn go_forward(_webview: &WebView) {}
    pub fn reload(_webview: &WebView, _ignore_cache: bool) {}
    pub fn stop(_webview: &WebView) {}
    pub fn apply_site_boost_css(_webview: &WebView, _css: &str) {}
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
    pub fn clear_webview2_browsing_data_granular(
        _webview: &WebView,
        _cookies: bool,
        _cache: bool,
        _local_storage: bool,
        _range_ms: Option<u64>,
    ) {
    }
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
    pub fn find_in_page(
        _webview: &WebView,
        _tab_id: String,
        _query: &str,
        _forward: bool,
        _match_case: bool,
        _find_next: bool,
        _proxy: EventLoopProxy<UserEvent>,
    ) {
    }
    pub fn stop_find(_webview: &WebView) {}
    pub fn capture_screenshot_async(
        _webview: &WebView,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: Value::Null,
        });
    }
    pub fn extract_reader_content_async(
        _webview: &WebView,
        _tab_id: String,
        _url: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: Value::Null,
        });
    }
    #[allow(clippy::too_many_arguments)]
    pub fn attach_tab_hooks(
        _webview: &WebView,
        _tab_id: String,
        _is_private: bool,
        _shield: Arc<Mutex<ShieldEngine>>,
        _boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        _download_settings: Arc<Mutex<DownloadSettings>>,
        _block_heavy_media: Arc<AtomicBool>,
        _proxy: EventLoopProxy<UserEvent>,
    ) {
    }
}

#[allow(unused_imports)]
pub use imp::clear_origin_storage_cdp;
pub use imp::{
    apply_network_throttle_cdp, apply_site_boost_css, apply_translated_nodes,
    apply_user_agent_preset, attach_accelerator_keys, attach_tab_hooks,
    capture_fullpage_screenshot_cdp, capture_screenshot_async, cleanup_tab_hooks,
    clear_webview2_browsing_data,
    clear_webview2_browsing_data_granular, control_tab_media, extract_reader_content_async,
    extract_translatable_nodes_async, find_in_page, focus_webview, get_webview_env_key,
    get_webview_process_pids, go_back, go_forward, open_devtools, print_to_pdf_async,
    refresh_tab_shield_script_with_js, reload, restore_translated_nodes, resume_webview,
    set_memory_usage_target_low, set_webview_muted, set_zoom_factor, stop, stop_find,
    suspend_webview, update_tracking_prevention,
};

#[cfg(test)]
mod tests {
    use super::{
        build_background_eco_throttle_script, build_clear_origin_storage_cdp_params,
        format_ipc_event_json, format_ipc_response_json, inspect_download_safety,
        is_heavy_media_request, is_trusted_oauth_popup_url,
    };
    use serde_json::{json, Value};

    #[cfg(target_os = "windows")]
    #[test]
    fn permission_and_shortcut_mappings_align_with_frontend_contracts() {
        use super::imp::map_accelerator_to_shortcut;
        use super::permissions::permission_kind_to_str;
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY, COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
        };

        assert_eq!(
            permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ),
            ("clipboard-read", true)
        );
        assert_eq!(
            permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY),
            ("media", false)
        );
        assert_eq!(
            map_accelerator_to_shortcut(0x42, true, false, false),
            Some(("view.sidebar", true))
        );
        assert_eq!(
            map_accelerator_to_shortcut(0x42, true, true, false),
            Some(("view.bookmarksBar", true))
        );
    }

    #[test]
    fn heavy_media_detection_matches_video_and_streaming_subresources() {
        assert!(is_heavy_media_request("media", "https://cdn.example/video"));
        assert!(is_heavy_media_request(
            "fetch",
            "https://cdn.example/stream/master.m3u8?token=1"
        ));
        assert!(is_heavy_media_request("xhr", "https://cdn.example/clip.MP4"));
        assert!(!is_heavy_media_request(
            "document",
            "https://cdn.example/clip.mp4"
        ));
        assert!(!is_heavy_media_request(
            "script",
            "https://cdn.example/player.js"
        ));
    }

    #[test]
    fn trusted_oauth_popup_url_classification() {
        assert!(is_trusted_oauth_popup_url(
            "https://accounts.google.com/gsi/select?client_id=123"
        ));
        assert!(is_trusted_oauth_popup_url(
            "https://appleid.apple.com/auth/authorize?response_type=code"
        ));
        assert!(is_trusted_oauth_popup_url(
            "https://api.x.com/oauth/authenticate?oauth_token=abc"
        ));

        assert!(!is_trusted_oauth_popup_url(
            "http://accounts.google.com/gsi/select"
        ));
        assert!(!is_trusted_oauth_popup_url(
            "https://accounts.google.com.evil.test/gsi/select"
        ));
        assert!(!is_trusted_oauth_popup_url("https://example.com/login"));
    }

    #[test]
    fn ipc_json_envelopes_match_protocol_contract() {
        let res_raw = format_ipc_response_json(
            "req-42",
            true,
            &json!({ "tabs": 3, "active": "tab-1" }),
        );
        let res_val: Value = serde_json::from_str(&res_raw).expect("valid response json");
        assert_eq!(res_val["t"], "res");
        assert_eq!(res_val["id"], "req-42");
        assert_eq!(res_val["ok"], true);
        assert_eq!(res_val["p"]["tabs"], 3);
        assert_eq!(res_val["p"]["active"], "tab-1");

        let err_raw = format_ipc_response_json("req-99", false, &json!("Permission denied"));
        let err_val: Value = serde_json::from_str(&err_raw).expect("valid error json");
        assert_eq!(err_val["t"], "res");
        assert_eq!(err_val["id"], "req-99");
        assert_eq!(err_val["ok"], false);
        assert_eq!(err_val["p"], "Permission denied");

        let ev_raw = format_ipc_event_json(
            "event:permission-prompt",
            &json!({ "requestId": "abc", "origin": "https://example.com" }),
        );
        let ev_val: Value = serde_json::from_str(&ev_raw).expect("valid event json");
        assert_eq!(ev_val["t"], "ev");
        assert_eq!(ev_val["ch"], "event:permission-prompt");
        assert_eq!(ev_val["p"]["requestId"], "abc");
        assert_eq!(ev_val["p"]["origin"], "https://example.com");
    }

    #[test]
    fn cdp_clear_origin_storage_params_validate_and_canonicalize() {
        let params_raw =
            build_clear_origin_storage_cdp_params("https://Example.com/some/path?q=1")
                .expect("http/https origin should be accepted");
        let parsed: Value = serde_json::from_str(&params_raw).expect("valid cdp json");
        assert_eq!(parsed["origin"], "https://example.com");
        assert_eq!(
            parsed["storageTypes"],
            "cookies,local_storage,indexeddb,cache_storage,service_workers"
        );

        assert!(build_clear_origin_storage_cdp_params("").is_none());
        assert!(build_clear_origin_storage_cdp_params("javascript:alert(1)").is_none());
        assert!(build_clear_origin_storage_cdp_params("aether://settings").is_none());
    }

    #[test]
    fn background_eco_throttle_script_encodes_background_and_restore_states() {
        let bg_script = build_background_eco_throttle_script(true, true, 5);
        assert!(bg_script.contains("const isBg = true;"));
        assert!(bg_script.contains("const suspendMedia = true;"));
        assert!(bg_script.contains("const minInterval = 200;"));

        let active_script = build_background_eco_throttle_script(false, false, 60);
        assert!(active_script.contains("const isBg = false;"));
        assert!(active_script.contains("const suspendMedia = false;"));
        assert!(active_script.contains("const minInterval = 0;"));
    }

    #[test]
    fn download_safety_flags_executables_and_double_extensions() {
        let (danger_exe, reason_exe) = inspect_download_safety("installer.exe");
        assert!(danger_exe);
        assert!(reason_exe.unwrap().contains(".exe"));

        let (danger_dbl, reason_dbl) = inspect_download_safety("invoice.pdf.ps1");
        assert!(danger_dbl);
        assert!(reason_dbl.unwrap().contains("double extension"));

        let (safe_pdf, reason_pdf) = inspect_download_safety("report.pdf");
        assert!(!safe_pdf);
        assert!(reason_pdf.is_none());
    }
}
