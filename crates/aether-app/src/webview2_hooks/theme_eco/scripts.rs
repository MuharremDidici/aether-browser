//! Background eco rAF/media throttling scripts, `TrySuspend`/`Resume`, memory target level,
//! and Shadow-DOM-aware media/PiP control via CDP.

use super::flags::detect_primary_monitor_refresh_hz;
use crate::events::UserEvent;
use crate::webview2_hooks::AsWebViewRef;
use tao::event_loop::EventLoopProxy;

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

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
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
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use webview2_com::{
        AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        CallDevToolsProtocolMethodCompletedHandler, TrySuspendCompletedHandler,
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
                                .unwrap_or_else(|| {
                                    serde_json::json!({ "ok": false, "error": "PiP returned no value" })
                                })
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
}

pub use imp::{
    apply_background_eco_throttle_for_tab, cleanup_tab_eco_script, control_tab_media_async,
    resume_webview, set_memory_usage_target_low, suspend_webview, toggle_pip_for_tab,
};
