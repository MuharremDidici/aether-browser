//! WebView2 theme mapping, Chromium hardening flags, Eco throttling, memory target,
//! media/audio controls, tracking prevention, User-Agent presets, and browsing data clearing.

use super::AsWebViewRef;
use crate::events::UserEvent;
use aether_core::models::ShieldConfig;
use std::collections::HashSet;
use std::sync::OnceLock;
use tao::event_loop::EventLoopProxy;

static PRIMARY_MONITOR_REFRESH_HZ: OnceLock<u32> = OnceLock::new();

/// Normalizes a raw display refresh rate into `60..=360` Hz, falling back to `60` when `<= 1`.
pub fn normalize_monitor_refresh_hz(raw_hz: u32) -> u32 {
    if raw_hz <= 1 {
        60
    } else {
        raw_hz.clamp(60, 360)
    }
}

/// Detects and caches the primary monitor's refresh rate in Hz (clamped `60..=360`, fallback `60`).
pub fn detect_primary_monitor_refresh_hz() -> u32 {
    *PRIMARY_MONITOR_REFRESH_HZ.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            use windows::Win32::Graphics::Gdi::{
                EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS,
            };
            let mut devmode = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            // SAFETY: `devmode.dmSize` is initialized to `size_of::<DEVMODEW>()` for `EnumDisplaySettingsW`.
            let ok = unsafe {
                EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut devmode).as_bool()
            };
            if ok {
                return normalize_monitor_refresh_hz(devmode.dmDisplayFrequency);
            }
        }
        60
    })
}

fn split_browser_args(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

const BLOCKED_EXTERNAL_WEBVIEW2_FLAGS: &[&str] = &[
    "no-sandbox",
    "disable-web-security",
    "remote-debugging-port",
    "remote-debugging-pipe",
    "user-data-dir",
    "proxy-server",
    "proxy-pac-url",
    "proxy-bypass-list",
    "disable-quic",
    "disable-site-isolation-trials",
    "allow-running-insecure-content",
    "ignore-certificate-errors",
    "load-extension",
    "disable-extensions-except",
    "disable-gpu-sandbox",
];

fn is_value_taking_blocked_flag(bare_flag: &str) -> bool {
    matches!(
        bare_flag,
        "remote-debugging-port"
            | "user-data-dir"
            | "proxy-server"
            | "proxy-pac-url"
            | "proxy-bypass-list"
            | "load-extension"
            | "disable-extensions-except"
    )
}

fn browser_arg_key(arg: &str) -> String {
    let trimmed = arg.trim_matches('"');
    trimmed
        .split_once('=')
        .map(|(k, _)| k)
        .unwrap_or(trimmed)
        .to_ascii_lowercase()
}

/// Merges Aether's mandatory WebView2 security flags with optional external
/// `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, stripping dangerous sandbox/security-bypass
/// flags from `external_args` and preserving Aether's security flags without duplicating
/// existing flags.
pub fn merge_mandatory_webview2_args(aether_args: &str, external_args: Option<&str>) -> String {
    let mut merged = Vec::new();
    let mut seen_keys = HashSet::new();

    for token in split_browser_args(aether_args) {
        let key = browser_arg_key(&token);
        if seen_keys.insert(key) {
            merged.push(token);
        }
    }

    if let Some(ext) = external_args {
        let mut skip_next_value = false;
        for token in split_browser_args(ext) {
            let unquoted = token.trim_matches('"');
            if skip_next_value {
                skip_next_value = false;
                if !unquoted.starts_with('-') {
                    continue;
                }
            }
            let key = browser_arg_key(&token);
            let bare = key.trim_start_matches('-');
            if BLOCKED_EXTERNAL_WEBVIEW2_FLAGS.contains(&bare) {
                if !unquoted.contains('=') && is_value_taking_blocked_flag(bare) {
                    skip_next_value = true;
                }
                continue;
            }
            if seen_keys.insert(key) {
                merged.push(token);
            }
        }
    }

    merged.join(" ")
}

/// Maps an Aether `ThemeMode` string to canonical WebView2 color scheme name (`"light" | "dark" | "auto"`).
pub fn map_theme_to_color_scheme_name(theme: &str) -> &'static str {
    match theme.trim().to_ascii_lowercase().as_str() {
        "light" | "paper" => "light",
        "dark" | "midnight" | "nord" | "rose-pine" | "forest" => "dark",
        _ => "auto",
    }
}

/// Builds Chromium / WebView2 `AdditionalBrowserArguments` for:
/// - DNS-over-HTTPS (Cloudflare / Quad9 / Mullvad / NextDNS / Custom HTTPS template)
/// - Local Aether Tunnel HTTP proxy (`--proxy-server=http://127.0.0.1:<port>` + strict loopback bypass)
/// - WebRTC IP leak protection (`--webrtc-ip-handling-policy=disable_non_proxied_udp`)
/// - Disabling Google Privacy Sandbox (Topics, FLEDGE, Attribution Reporting)
/// - Enabling Partitioned Cookies (CHIPS), Strict Origin Isolation, & EncryptedClientHello (ECH)
/// - Disabling GPU acceleration when `hardware_accel == false` (Ultra-Eco mode)
pub fn build_chromium_hardening_args(
    shield_config: &ShieldConfig,
    hardware_accel: bool,
    proxy_port: u16,
) -> String {
    let mut disable_features = vec!["msWebOOUI", "msPdfOOUI"];
    if !shield_config.smartscreen_enabled {
        disable_features.push("msSmartScreenProtection");
    }
    disable_features.extend_from_slice(&[
        "InterestFeedContentSuggestions",
        "Topics",
        "Fledge",
        "PrivacySandboxAdsAPIsOverride",
        "AttributionReporting",
        "BrowsingTopics",
        "InterestGroupStorage",
        "AdInterestGroupAPI",
        "FencedFrames",
    ]);

    let mut enable_features = vec!["PartitionedCookies"];
    if shield_config.strict_origin_isolation {
        enable_features.push("StrictOriginIsolation");
    }
    enable_features.extend_from_slice(&["EncryptedClientHello", "RemoveRedirectionBitmap"]);

    let mut args: Vec<String> = vec![
        "--webrtc-ip-handling-policy=disable_non_proxied_udp".to_string(),
        format!("--disable-features={}", disable_features.join(",")),
        format!("--enable-features={}", enable_features.join(",")),
    ];

    if proxy_port > 0 {
        args.push(format!("--proxy-server=http://127.0.0.1:{proxy_port}"));
        args.push(
            "--proxy-bypass-list=aether.localhost;aether-chrome.localhost;<-loopback>".to_string(),
        );
        // Force HTTP/1.1 & HTTP/2 over the local TCP switchboard so HTTP/3 QUIC (UDP 443)
        // never bypasses Tor, DoH, or DPI routing.
        args.push("--disable-quic".to_string());
    }

    // Only configure Chromium's static startup DoH resolver when no local switchboard proxy is active;
    // when proxy_port > 0, Aether Tunnel owns DoH/Tor DNS resolution dynamically without leaks.
    if proxy_port == 0 && shield_config.enabled && shield_config.doh_enabled {
        let template = match shield_config
            .doh_provider
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "quad9" => Some("https://dns.quad9.net/dns-query"),
            "google" => Some("https://dns.google/dns-query"),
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

/// Builds an idempotent JS snippet that throttles `requestAnimationFrame` and pauses muted/audioless
/// `<video>`/`<audio>` elements when a tab is backgrounded, and restores them when active.
pub fn build_background_eco_throttle_script(
    is_background: bool,
    suspend_audioless_media: bool,
    max_fps: u32,
) -> String {
    let cap_hz = detect_primary_monitor_refresh_hz();
    let min_floor_ms = (1000u32 / cap_hz).max(1);
    let min_interval_ms: u32 = if is_background && max_fps > 0 {
        let clamped = max_fps.clamp(1, cap_hz);
        (1000u32 / clamped).max(min_floor_ms)
    } else {
        0
    };
    format!(
        r#"(() => {{
  try {{
    const isBg = {is_background};
    const suspendMedia = {suspend_audioless_media};
    const minInterval = {min_interval_ms};
    const findController = () => {{
      if (typeof Object.getOwnPropertySymbols !== 'function') return null;
      const syms = Object.getOwnPropertySymbols(window);
      for (let i = 0; i < syms.length; i++) {{
        const v = window[syms[i]];
        if (v && typeof v === 'object' && typeof v.setEcoThrottleState === 'function') {{
          return v;
        }}
      }}
      return null;
    }};
    let ctrl = findController();
    if (!ctrl) {{
      const origRaf = window.requestAnimationFrame.bind(window);
      const origCaf = window.cancelAnimationFrame.bind(window);
      const pending = new Map();
      let nextId = 1;
      const state = {{
        bg: false,
        suspendMedia: false,
        minInterval: 0,
        lastRun: 0,
        pausedSet: new WeakSet(),
      }};
      const suspendCheck = (m) => {{
        try {{
          if (!state.bg || !state.suspendMedia || !m || m.paused) return;
          const isMutedOrSilent = Boolean(m.muted || m.volume === 0);
          const isAudiolessVideo = m.tagName === 'VIDEO'
            && m.readyState >= 2
            && m.currentTime > 0.25
            && typeof m.webkitAudioDecodedByteCount === 'number'
            && m.webkitAudioDecodedByteCount === 0;
          if (isMutedOrSilent || isAudiolessVideo) {{
            state.pausedSet.add(m);
            m.pause();
          }}
        }} catch (_) {{}}
      }};
      if (typeof document !== 'undefined' && document.addEventListener) {{
        document.addEventListener('DOMContentLoaded', () => {{
          if (!state.bg || !state.suspendMedia) return;
          document.querySelectorAll('video, audio').forEach(suspendCheck);
        }});
        document.addEventListener('play', (e) => {{
          if (!state.bg || !state.suspendMedia) return;
          const target = e && e.target;
          if (target && (target.tagName === 'VIDEO' || target.tagName === 'AUDIO')) {{
            suspendCheck(target);
          }}
        }}, true);
      }}
      window.requestAnimationFrame = function(cb) {{
        if (typeof cb !== 'function') return origRaf(cb);
        if (!state.bg || state.minInterval <= {min_floor_ms}) {{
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
      ctrl = {{
        setEcoThrottleState(nextBg, nextSuspend, nextMinInterval) {{
          state.bg = nextBg;
          state.suspendMedia = nextSuspend;
          state.minInterval = nextBg ? nextMinInterval : 0;
          const mediaEls = document.querySelectorAll('video, audio');
          if (nextBg && nextSuspend) {{
            mediaEls.forEach(suspendCheck);
          }} else if (!nextBg) {{
            mediaEls.forEach((m) => {{
              try {{
                if (state.pausedSet.has(m)) {{
                  state.pausedSet.delete(m);
                  if (m.paused && m.isConnected) {{
                    const p = m.play();
                    if (p && typeof p.catch === 'function') p.catch(() => {{}});
                  }}
                }}
              }} catch (_) {{}}
            }});
          }}
        }},
      }};
      const sym = typeof Symbol === 'function' ? Symbol() : null;
      if (sym) {{
        try {{
          Object.defineProperty(window, sym, {{
            value: ctrl,
            enumerable: false,
            configurable: false,
          }});
        }} catch (_) {{}}
      }}
    }}
    ctrl.setEcoThrottleState(isBg, suspendMedia, minInterval);
  }} catch (_) {{}}
}})()"#
    )
}

const SHADOW_DOM_MEDIA_COLLECTOR_JS: &str = "const collect = (tag) => { const out = []; const seen = new Set(); const walk = (root, d) => { if (!root || d > 4 || out.length >= 32) return; root.querySelectorAll(tag).forEach((el) => { if (!seen.has(el)) { seen.add(el); out.push(el); } }); if (d < 4) { const all = root.querySelectorAll('*'); const cap = Math.min(all.length, 400); for (let i = 0; i < cap && out.length < 32; i++) { const sr = all[i] && all[i].shadowRoot; if (sr) walk(sr, d + 1); } } }; walk(document, 0); return out; };";

/// Builds a bounded, Shadow-DOM-aware JS snippet for HTML5 media control (`play | pause | toggle | pip`).
/// Returns `None` for unsupported actions.
#[cfg(test)]
pub fn build_media_control_script(action: &str) -> Option<String> {
    match action {
        "play" => Some(format!(
            "(() => {{ {SHADOW_DOM_MEDIA_COLLECTOR_JS} const list = collect('video,audio'); const targets = list.filter((m) => !m.ended); (targets.length ? targets : list).forEach((m) => {{ try {{ const p = m.play(); if (p && typeof p.catch === 'function') p.catch(() => {{}}); }} catch (_) {{}} }}); }})()"
        )),
        "pause" => Some(format!(
            "(() => {{ {SHADOW_DOM_MEDIA_COLLECTOR_JS} collect('video,audio').forEach((m) => {{ try {{ m.pause(); }} catch (_) {{}} }}); }})()"
        )),
        "toggle" => Some(format!(
            "(() => {{ {SHADOW_DOM_MEDIA_COLLECTOR_JS} const list = collect('video,audio'); const playing = list.some((m) => !m.paused && !m.ended); if (playing) {{ list.forEach((m) => {{ try {{ m.pause(); }} catch (_) {{}} }}); }} else {{ const targets = list.filter((m) => !m.ended); (targets.length ? targets : list).forEach((m) => {{ try {{ const p = m.play(); if (p && typeof p.catch === 'function') p.catch(() => {{}}); }} catch (_) {{}} }}); }} }})()"
        )),
        "pip" => Some(format!(
            "(async () => {{ try {{ {SHADOW_DOM_MEDIA_COLLECTOR_JS} if (document.pictureInPictureElement) {{ await document.exitPictureInPicture(); return; }} const vids = collect('video'); const score = (v) => {{ const r = v.getBoundingClientRect(); return (r.width || 0) * (r.height || 0); }}; const playing = vids.filter((v) => !v.paused && !v.ended).sort((a, b) => score(b) - score(a)); const v = playing[0] || vids.sort((a, b) => score(b) - score(a))[0]; if (!v) return; await v.requestPictureInPicture(); }} catch (_) {{}} }})()"
        )),
        "exit-pip" => Some(
            "(async () => { try { if (document.pictureInPictureElement) { await document.exitPictureInPicture(); } } catch (_) {} })()"
                .to_string(),
        ),
        _ => None,
    }
}

/// Applies or clears background eco throttling (pausing muted/audioless media and throttling
/// `requestAnimationFrame` to `max_fps`) on a tab `WebView`.
pub fn apply_background_eco_throttle<W: AsWebViewRef + ?Sized>(
    webview: &W,
    is_background: bool,
    suspend_audioless_media: bool,
    max_fps: u32,
) {
    let script =
        build_background_eco_throttle_script(is_background, suspend_audioless_media, max_fps);
    let _ = webview.wv_eval(&script);
}

#[derive(Debug, Default, Clone)]
pub(crate) struct EcoScriptSlot {
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub generation: u64,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub script_id: Option<String>,
    pub last_params: Option<(bool, bool, u32)>,
}

/// Returns `true` and updates `last_params` when `(throttle, suspend_media, max_fps)` changed
/// for `tab_id` (or was never applied yet); returns `false` when unchanged so callers skip
/// redundant `evaluate_script` and COM `Remove/AddScript` churn.
pub(crate) fn should_apply_eco_throttle_memo(
    map: &mut std::collections::HashMap<String, EcoScriptSlot>,
    tab_id: &str,
    params: (bool, bool, u32),
) -> bool {
    let slot = map.entry(tab_id.to_string()).or_default();
    if slot.last_params == Some(params) {
        return false;
    }
    slot.last_params = Some(params);
    true
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile2, ICoreWebView2Profile3, ICoreWebView2Settings2, ICoreWebView2_13,
        ICoreWebView2_19, ICoreWebView2_3, ICoreWebView2_8, COREWEBVIEW2_BROWSING_DATA_KINDS,
        COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE,
        COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES,
        COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB,
        COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED,
        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE, COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
    };
    use webview2_com::{
        AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        CallDevToolsProtocolMethodCompletedHandler, ClearBrowsingDataCompletedHandler,
        TrySuspendCompletedHandler,
    };
    use windows::core::{w, Interface, HSTRING};

    thread_local! {
        static TAB_ECO_SCRIPTS: RefCell<HashMap<String, EcoScriptSlot>> = RefCell::new(HashMap::new());
    }

    pub fn cleanup_tab_eco_script(tab_id: &str) {
        TAB_ECO_SCRIPTS.with(|m| {
            m.borrow_mut().remove(tab_id);
        });
    }

    /// Registers the Eco rAF throttle via `AddScriptToExecuteOnDocumentCreated` so navigations
    /// in background tabs inherit throttling immediately, AND applies it to the live document.
    pub fn apply_background_eco_throttle_for_tab<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: &str,
        is_background: bool,
        suspend_audioless_media: bool,
        max_fps: u32,
    ) {
        let params = (is_background, suspend_audioless_media, max_fps);
        let should_apply = TAB_ECO_SCRIPTS.with(|m| {
            let mut map = m.borrow_mut();
            should_apply_eco_throttle_memo(&mut map, tab_id, params)
        });
        if !should_apply {
            return;
        }

        let script =
            build_background_eco_throttle_script(is_background, suspend_audioless_media, max_fps);
        let _ = webview.wv_eval(&script);

        // SAFETY: Updates per-tab document-created Eco throttle script on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                return;
            };
            let (old_id, gen) = TAB_ECO_SCRIPTS.with(|m| {
                let mut map = m.borrow_mut();
                let entry = map.entry(tab_id.to_string()).or_default();
                entry.generation = entry.generation.wrapping_add(1);
                (entry.script_id.take(), entry.generation)
            });
            if let Some(id) = old_id {
                let id_h = HSTRING::from(id);
                let _ = core.RemoveScriptToExecuteOnDocumentCreated(&id_h);
            }
            if !is_background {
                return;
            }
            let script_h = HSTRING::from(script);
            let tid = tab_id.to_string();
            let core_cb = core.clone();
            let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                move |hr, new_id| {
                    if hr.is_ok() && !new_id.is_empty() {
                        let stale = TAB_ECO_SCRIPTS.with(|m| {
                            let mut map = m.borrow_mut();
                            if let Some(slot) = map.get_mut(&tid) {
                                if slot.generation == gen {
                                    slot.script_id = Some(new_id.clone());
                                    return false;
                                }
                            }
                            true
                        });
                        if stale {
                            let id_h = HSTRING::from(new_id);
                            let _ = core_cb.RemoveScriptToExecuteOnDocumentCreated(&id_h);
                        }
                    }
                    Ok(())
                },
            ));
            let _ = core.AddScriptToExecuteOnDocumentCreated(&script_h, &handler);
        }
    }

    pub fn suspend_webview<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        // SAFETY: Invokes `ICoreWebView2_3::TrySuspend` on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    let tid = tab_id.clone();
                    let prx = proxy.clone();
                    let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, ok| {
                        let succeeded = hr.is_ok() && ok;
                        let _ = prx.send_event(UserEvent::TabSuspendCompleted {
                            tab_id: tid.clone(),
                            succeeded,
                        });
                        Ok(())
                    }));
                    if core3.TrySuspend(&handler).is_ok() {
                        return;
                    }
                }
            }
        }
        let _ = proxy.send_event(UserEvent::TabSuspendCompleted {
            tab_id,
            succeeded: false,
        });
    }

    pub fn resume_webview<W: AsWebViewRef + ?Sized>(webview: &W) {
        // SAFETY: Invokes `ICoreWebView2_3::Resume` on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    let _ = core3.Resume();
                }
            }
        }
    }

    /// Sets WebView2 memory usage target level (`ICoreWebView2_19::SetMemoryUsageTargetLevel`).
    /// Returns `true` if applied, or `false` cleanly on older WebView2 runtimes.
    pub fn set_memory_usage_target_low<W: AsWebViewRef + ?Sized>(webview: &W, low: bool) -> bool {
        // SAFETY: Updates memory usage target on a live `ICoreWebView2_19` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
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

    /// Async media control handler that awaits `play`/`pause`/`toggle`/`pip` via CDP `Runtime.evaluate`
    /// and resolves IPC with confirmed DOM media state (`hasMedia`, `isPlaying`, `isPaused`, or `active` for PiP).
    pub fn control_tab_media_async<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: String,
        action: &str,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let expr = match action {
            "pip" => format!(
                r#"(async () => {{
  try {{
    if (document.pictureInPictureElement) {{
      await document.exitPictureInPicture();
      return {{ ok: true, active: false }};
    }}
    {SHADOW_DOM_MEDIA_COLLECTOR_JS}
    const vids = collect('video');
    const area = (v) => {{ const r = v.getBoundingClientRect(); return (r.width || 0) * (r.height || 0); }};
    const playing = vids.filter(v => !v.paused && !v.ended).sort((a, b) => area(b) - area(a));
    const target = playing[0] || vids.sort((a, b) => area(b) - area(a))[0];
    if (!target) return {{ ok: false, error: 'No video element found on page' }};
    await target.requestPictureInPicture();
    return {{ ok: true, active: true }};
  }} catch (e) {{
    return {{ ok: false, error: String(e && e.message ? e.message : e) }};
  }}
}})()"#
            ),
            "exit-pip" => r#"(async () => {
  try {
    if (document.pictureInPictureElement) {
      await document.exitPictureInPicture();
    }
    return { ok: true, active: false };
  } catch (e) {
    return { ok: false, error: String(e && e.message ? e.message : e) };
  }
})()"#
                .to_string(),
            "play" | "pause" | "toggle" => format!(
                r#"(async () => {{
  try {{
    {SHADOW_DOM_MEDIA_COLLECTOR_JS}
    const list = collect('video,audio');
    if (!list.length) return {{ ok: false, hasMedia: false, isPlaying: false, isPaused: false, error: 'No media element found on page' }};
    const act = {action_json};
    const doPlay = async () => {{
      const targets = list.filter((m) => !m.ended);
      await Promise.allSettled((targets.length ? targets : list).map((m) => {{
        try {{
          const p = m.play();
          return p && typeof p.then === 'function' ? p : Promise.resolve();
        }} catch (e) {{
          return Promise.reject(e);
        }}
      }}));
    }};
    const doPause = () => {{
      list.forEach((m) => {{ try {{ m.pause(); }} catch (_) {{}} }});
    }};
    if (act === 'play') {{
      await doPlay();
    }} else if (act === 'pause') {{
      doPause();
    }} else if (list.some((m) => !m.paused && !m.ended)) {{
      doPause();
    }} else {{
      await doPlay();
    }}
    const isPlaying = list.some((m) => !m.paused && !m.ended);
    return {{ ok: true, hasMedia: true, isPlaying, isPaused: !isPlaying }};
  }} catch (e) {{
    return {{ ok: false, error: String(e && e.message ? e.message : e) }};
  }}
}})()"#,
                action_json = serde_json::to_string(action).unwrap_or_else(|_| "\"toggle\"".into()),
            ),
            _ => {
                if !ipc_id.is_empty() {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: serde_json::json!({ "ok": false, "error": "Unsupported media action" }),
                    });
                }
                return;
            }
        };
        let params = serde_json::json!({
            "expression": expr,
            "awaitPromise": true,
            "returnByValue": true,
            "userGesture": true,
        })
        .to_string();
        type MediaFinishSlot = Arc<Mutex<Option<(String, String, EventLoopProxy<UserEvent>)>>>;
        let finish_slot: MediaFinishSlot = Arc::new(Mutex::new(Some((tab_id, ipc_id, proxy))));
        // SAFETY: Invokes CDP `Runtime.evaluate` for media/PiP control on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                if let Some((_, id, p)) = finish_slot.lock().ok().and_then(|mut g| g.take()) {
                    if !id.is_empty() {
                        let _ = p.send_event(UserEvent::ResolveIpc {
                            id,
                            ok: true,
                            payload: serde_json::json!({ "ok": false, "error": "CoreWebView2 unavailable" }),
                        });
                    }
                }
                return;
            };
            let params_h = HSTRING::from(params);
            let cb_slot = Arc::clone(&finish_slot);
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |hr, raw| {
                    if let Some((tid, id, p)) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                        let payload = if hr.is_ok() {
                            let parsed: serde_json::Value =
                                serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
                            parsed
                            .get("result")
                            .and_then(|r| r.get("value"))
                            .cloned()
                            .unwrap_or_else(|| serde_json::json!({ "ok": false, "error": "PiP returned no value" }))
                        } else {
                            serde_json::json!({ "ok": false, "error": format!("CDP Runtime.evaluate failed: {hr:?}") })
                        };
                        if !tid.is_empty()
                            && payload.get("ok").and_then(|v| v.as_bool()) == Some(true)
                        {
                            if let Some(active) = payload.get("active").and_then(|v| v.as_bool()) {
                                let _ = p.send_event(UserEvent::TabMediaStateChanged {
                                    tab_id: tid,
                                    is_pip: active,
                                });
                            }
                        }
                        if !id.is_empty() {
                            let _ = p.send_event(UserEvent::ResolveIpc {
                                id,
                                ok: true,
                                payload,
                            });
                        }
                    }
                    Ok(())
                },
            ));
            if let Err(e) =
                core.CallDevToolsProtocolMethod(w!("Runtime.evaluate"), &params_h, &handler)
            {
                if let Some((_, id, p)) = finish_slot.lock().ok().and_then(|mut g| g.take()) {
                    if !id.is_empty() {
                        let _ = p.send_event(UserEvent::ResolveIpc {
                            id,
                            ok: true,
                            payload: serde_json::json!({ "ok": false, "error": format!("CDP PiP call failed: {e}") }),
                        });
                    }
                }
            }
        }
    }

    /// Exits Picture-in-Picture (when `enable` is false) or toggles PiP on `webview`.
    pub fn toggle_pip_for_tab<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: String,
        enable: bool,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let action = if enable { "pip" } else { "exit-pip" };
        control_tab_media_async(webview, tab_id, action, String::new(), proxy);
    }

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
    use super::*;

    pub fn cleanup_tab_eco_script(_tab_id: &str) {}
    pub fn apply_background_eco_throttle_for_tab<W: AsWebViewRef + ?Sized>(
        webview: &W,
        _tab_id: &str,
        is_background: bool,
        suspend_audioless_media: bool,
        max_fps: u32,
    ) {
        apply_background_eco_throttle(webview, is_background, suspend_audioless_media, max_fps);
    }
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
    pub fn suspend_webview<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        tab_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::TabSuspendCompleted {
            tab_id,
            succeeded: false,
        });
    }
    pub fn resume_webview<W: AsWebViewRef + ?Sized>(_webview: &W) {}
    pub fn set_memory_usage_target_low<W: AsWebViewRef + ?Sized>(_webview: &W, _low: bool) -> bool {
        false
    }
    pub fn control_tab_media_async<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _tab_id: String,
        _action: &str,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        if !ipc_id.is_empty() {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: serde_json::json!({ "ok": false, "error": "PiP unsupported on non-Windows" }),
            });
        }
    }
    pub fn toggle_pip_for_tab<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _tab_id: String,
        _enable: bool,
        _proxy: EventLoopProxy<UserEvent>,
    ) {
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
    apply_background_eco_throttle_for_tab, apply_user_agent_preset, cleanup_tab_eco_script,
    clear_webview2_browsing_data, clear_webview2_browsing_data_granular,
    clear_webview2_browsing_data_granular_with_done, control_tab_media_async, resume_webview,
    set_memory_usage_target_low, set_preferred_color_scheme, set_webview_muted, set_zoom_factor,
    suspend_webview, toggle_pip_for_tab, update_tracking_prevention_with_strict,
};

#[cfg(test)]
mod tests {
    use super::{
        build_background_eco_throttle_script, build_chromium_hardening_args,
        detect_primary_monitor_refresh_hz, map_theme_to_color_scheme_name,
        merge_mandatory_webview2_args, normalize_monitor_refresh_hz,
    };
    use aether_core::models::ShieldConfig;

    #[test]
    fn background_eco_throttle_script_encodes_background_and_restore_states() {
        let bg_script = build_background_eco_throttle_script(true, true, 5);
        assert!(bg_script.contains("const isBg = true;"));
        assert!(bg_script.contains("const suspendMedia = true;"));
        assert!(bg_script.contains("const minInterval = 200;"));
        assert!(!bg_script.contains("__aether"));
        assert!(!bg_script.contains("Symbol.for"));
        assert!(bg_script.contains("Symbol()"));

        let active_script = build_background_eco_throttle_script(false, false, 60);
        assert!(active_script.contains("const isBg = false;"));
        assert!(active_script.contains("const suspendMedia = false;"));
        assert!(active_script.contains("const minInterval = 0;"));
        assert!(!active_script.contains("__aether"));
    }

    #[test]
    fn theme_maps_all_eight_modes_to_preferred_color_scheme() {
        assert_eq!(map_theme_to_color_scheme_name("light"), "light");
        assert_eq!(map_theme_to_color_scheme_name("paper"), "light");
        assert_eq!(map_theme_to_color_scheme_name("dark"), "dark");
        assert_eq!(map_theme_to_color_scheme_name("midnight"), "dark");
        assert_eq!(map_theme_to_color_scheme_name("nord"), "dark");
        assert_eq!(map_theme_to_color_scheme_name("rose-pine"), "dark");
        assert_eq!(map_theme_to_color_scheme_name("forest"), "dark");
        assert_eq!(map_theme_to_color_scheme_name("system"), "auto");
    }

    #[test]
    fn chromium_hardening_args_include_proxy_ech_and_strict_loopback_bypass() {
        let cfg = ShieldConfig::default();
        let with_proxy = build_chromium_hardening_args(&cfg, true, 49152);
        assert!(with_proxy.contains("--proxy-server=http://127.0.0.1:49152"));
        assert!(with_proxy
            .contains("--proxy-bypass-list=aether.localhost;aether-chrome.localhost;<-loopback>"));
        assert!(with_proxy.contains("--disable-quic"));
        assert!(!with_proxy.contains("--dns-over-https-mode=secure"));
        assert!(!with_proxy.contains("127.0.0.1;"));
        assert!(with_proxy.contains("EncryptedClientHello"));
        assert!(with_proxy.contains("RemoveRedirectionBitmap"));
        assert!(with_proxy.contains("msWebOOUI"));
        assert!(with_proxy.contains("msPdfOOUI"));
        assert!(!with_proxy.contains("msSmartScreenProtection"));
        assert!(!with_proxy.contains("StrictOriginIsolation"));
        assert!(!with_proxy.contains("CalculateNativeWinOcclusion"));
        assert!(!with_proxy.contains("--disable-gpu"));

        let without_proxy = build_chromium_hardening_args(&cfg, false, 0);
        assert!(!without_proxy.contains("--proxy-server="));
        assert!(!without_proxy.contains("--proxy-bypass-list="));
        assert!(!without_proxy.contains("--disable-quic"));
        assert!(without_proxy.contains("EncryptedClientHello"));
        assert!(without_proxy.contains("RemoveRedirectionBitmap"));
        assert!(without_proxy.contains("--disable-features=msWebOOUI,msPdfOOUI,"));
        assert!(!without_proxy.contains("msSmartScreenProtection"));
        assert!(without_proxy.contains("--disable-gpu"));

        let google_cfg = ShieldConfig {
            doh_provider: "google".into(),
            smartscreen_enabled: false,
            strict_origin_isolation: true,
            ..ShieldConfig::default()
        };
        let google_args = build_chromium_hardening_args(&google_cfg, true, 0);
        assert!(google_args.contains("--dns-over-https-templates=https://dns.google/dns-query"));
        assert!(google_args.contains("--dns-over-https-mode=secure"));
        assert!(google_args.contains("msSmartScreenProtection"));
        assert!(google_args.contains("StrictOriginIsolation"));
    }

    #[test]
    fn chromium_hardening_args_restore_native_win_occlusion() {
        let cfg = ShieldConfig::default();
        let args = build_chromium_hardening_args(&cfg, true, 0);
        assert!(!args.contains("CalculateNativeWinOcclusion"));
        assert!(args.contains("RemoveRedirectionBitmap"));
    }

    #[test]
    fn media_control_script_handles_valid_actions_shadow_dom_and_rejects_invalid() {
        use super::build_media_control_script;

        for action in ["play", "pause", "toggle", "pip"] {
            let script = build_media_control_script(action).expect("valid media action script");
            assert!(
                script.contains("shadowRoot"),
                "{action} should traverse open shadow roots"
            );
            if action == "play" || action == "toggle" {
                assert!(
                    script.contains("p.catch"),
                    "{action} must catch rejected play() promises"
                );
            }
            if action == "pip" {
                assert!(script.contains("requestPictureInPicture"));
                assert!(script.contains("exitPictureInPicture"));
            }
        }
        assert_eq!(build_media_control_script("unknown"), None);
        assert_eq!(build_media_control_script(""), None);
        let exit_script = build_media_control_script("exit-pip").expect("exit-pip script");
        assert!(exit_script.contains("exitPictureInPicture"));
    }

    #[test]
    fn monitor_refresh_hz_normalizes_clamps_and_caches() {
        assert_eq!(normalize_monitor_refresh_hz(0), 60);
        assert_eq!(normalize_monitor_refresh_hz(1), 60);
        assert_eq!(normalize_monitor_refresh_hz(50), 60);
        assert_eq!(normalize_monitor_refresh_hz(60), 60);
        assert_eq!(normalize_monitor_refresh_hz(144), 144);
        assert_eq!(normalize_monitor_refresh_hz(240), 240);
        assert_eq!(normalize_monitor_refresh_hz(360), 360);
        assert_eq!(normalize_monitor_refresh_hz(480), 360);
        let detected = detect_primary_monitor_refresh_hz();
        assert!((60..=360).contains(&detected));
        assert_eq!(detect_primary_monitor_refresh_hz(), detected);
    }

    #[test]
    fn merge_mandatory_webview2_args_keeps_security_flags_and_deduplicates() {
        let aether = "--webrtc-ip-handling-policy=disable_non_proxied_udp --proxy-server=http://127.0.0.1:49152 --disable-quic";
        let external = Some(
            "--enable-logging --v=1 --proxy-server=http://evil:9000 --disable-quic --webrtc-ip-handling-policy=default_public_interface_only",
        );
        let merged = merge_mandatory_webview2_args(aether, external);
        assert!(merged.contains("--proxy-server=http://127.0.0.1:49152"));
        assert!(!merged.contains("http://evil:9000"));
        assert!(merged.contains("--webrtc-ip-handling-policy=disable_non_proxied_udp"));
        assert!(!merged.contains("default_public_interface_only"));
        assert_eq!(merged.matches("--disable-quic").count(), 1);
        assert!(merged.contains("--enable-logging"));
        assert!(merged.contains("--v=1"));
        assert_eq!(merge_mandatory_webview2_args(aether, None), aether);
    }

    #[test]
    fn merge_mandatory_webview2_args_strips_all_dangerous_external_flags() {
        let aether = "--webrtc-ip-handling-policy=disable_non_proxied_udp";
        let dangerous = concat!(
            "--no-sandbox ",
            "-disable-web-security ",
            "--remote-debugging-port=9222 ",
            "--remote-debugging-port 9223 ",
            "--remote-debugging-pipe ",
            "--user-data-dir=C:\\evil\\profile ",
            "--user-data-dir C:\\evil\\profile2 ",
            "--proxy-server=http://evil:9000 ",
            "--proxy-server http://evil:9001 ",
            "--proxy-pac-url=http://evil/proxy.pac ",
            "--proxy-bypass-list=evil.com ",
            "--proxy-bypass-list *.evil.com ",
            "--disable-quic ",
            "--disable-site-isolation-trials ",
            "--allow-running-insecure-content ",
            "--ignore-certificate-errors ",
            "--load-extension=C:\\evil\\ext ",
            "--disable-extensions-except=C:\\evil\\ext ",
            "--disable-gpu-sandbox ",
            "--enable-logging"
        );
        let merged = merge_mandatory_webview2_args(aether, Some(dangerous));
        assert_eq!(
            merged,
            "--webrtc-ip-handling-policy=disable_non_proxied_udp --enable-logging"
        );
    }
}
