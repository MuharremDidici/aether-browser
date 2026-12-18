//! WebView2 process enumeration via `ICoreWebView2Environment13::GetProcessExtendedInfos`
//! (with `AssociatedFrameInfos()` frame URL extraction) and graceful fallback to
//! `ICoreWebView2Environment8::GetProcessInfos`.

/// Extended WebView2 process descriptor including associated frame source URLs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessExtendedInfo {
    pub pid: u32,
    pub kind: String,
    pub frame_urls: Vec<String>,
}

/// Enriches live `sync_pids` with cached frame URLs without re-appending exited PIDs.
pub(crate) fn merge_sync_pids_with_cached_frames(
    sync_pids: Vec<(u32, String)>,
    cached: &[ProcessExtendedInfo],
) -> Vec<ProcessExtendedInfo> {
    let mut merged: Vec<ProcessExtendedInfo> = Vec::with_capacity(sync_pids.len());
    for (pid, kind) in sync_pids {
        let frame_urls = cached
            .iter()
            .find(|c| c.pid == pid)
            .map(|c| c.frame_urls.clone())
            .unwrap_or_default();
        merged.push(ProcessExtendedInfo {
            pid,
            kind,
            frame_urls,
        });
    }
    merged
}

#[cfg(target_os = "windows")]
mod imp {
    use super::super::AsWebViewRef;
    use super::ProcessExtendedInfo;
    use std::collections::{HashMap, HashSet};
    use std::sync::{Mutex, OnceLock};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment13, ICoreWebView2Environment8, ICoreWebView2_2,
        COREWEBVIEW2_PROCESS_KIND, COREWEBVIEW2_PROCESS_KIND_BROWSER,
        COREWEBVIEW2_PROCESS_KIND_GPU, COREWEBVIEW2_PROCESS_KIND_PPAPI_BROKER,
        COREWEBVIEW2_PROCESS_KIND_PPAPI_PLUGIN, COREWEBVIEW2_PROCESS_KIND_RENDERER,
        COREWEBVIEW2_PROCESS_KIND_SANDBOX_HELPER, COREWEBVIEW2_PROCESS_KIND_UTILITY,
    };
    use webview2_com::{take_pwstr, GetProcessExtendedInfosCompletedHandler};
    use windows::core::{Interface, BOOL, PWSTR};

    const MAX_CACHED_ENVS: usize = 16;

    static EXTENDED_CACHE: OnceLock<Mutex<HashMap<usize, Vec<ProcessExtendedInfo>>>> =
        OnceLock::new();
    static IN_FLIGHT_ENVS: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();

    fn extended_cache() -> &'static Mutex<HashMap<usize, Vec<ProcessExtendedInfo>>> {
        EXTENDED_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn in_flight_envs() -> &'static Mutex<HashSet<usize>> {
        IN_FLIGHT_ENVS.get_or_init(|| Mutex::new(HashSet::new()))
    }

    pub fn evict_extended_cache_for_env(env_key: usize) {
        if let Ok(mut cache) = extended_cache().lock() {
            cache.remove(&env_key);
        }
        if let Ok(mut in_flight) = in_flight_envs().lock() {
            in_flight.remove(&env_key);
        }
    }

    pub fn prune_extended_cache(active_env_keys: &HashSet<usize>) {
        if let Ok(mut cache) = extended_cache().lock() {
            cache.retain(|k, _| active_env_keys.contains(k));
        }
    }

    fn process_kind_to_str(kind: COREWEBVIEW2_PROCESS_KIND) -> &'static str {
        if kind == COREWEBVIEW2_PROCESS_KIND_GPU {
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
        }
    }

    /// Returns an opaque identifier for the WebView2 `ICoreWebView2Environment` COM object so
    /// callers can deduplicate process queries across tabs sharing one `WebContext`.
    pub fn get_webview_env_key<W: AsWebViewRef + ?Sized>(webview: &W) -> Option<usize> {
        // SAFETY: Queries the COM `ICoreWebView2Environment` identity pointer on the UI STA thread.
        unsafe {
            let core = webview.wv_core()?;
            let core2 = core.cast::<ICoreWebView2_2>().ok()?;
            let env = core2.Environment().ok()?;
            Some(env.as_raw() as usize)
        }
    }

    /// Enumerates real Aether-owned WebView2 process PIDs & kinds via `BrowserProcessId()`
    /// and `ICoreWebView2Environment8::GetProcessInfos()`.
    pub fn get_webview_process_pids<W: AsWebViewRef + ?Sized>(webview: &W) -> Vec<(u32, String)> {
        let mut out: Vec<(u32, String)> = Vec::new();
        // SAFETY: Queries live WebView2 process info COM interfaces on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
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
                        let pid = pid_i32 as u32;
                        if !out.iter().any(|(p, _)| *p == pid) {
                            out.push((pid, process_kind_to_str(kind).to_string()));
                        }
                    }
                }
            }
        }
        out
    }

    fn trigger_extended_info_refresh(
        env13: &ICoreWebView2Environment13,
        env_key: usize,
        browser_pid: u32,
    ) {
        let can_start = in_flight_envs()
            .lock()
            .map(|mut g| g.insert(env_key))
            .unwrap_or(false);
        if !can_start {
            return;
        }

        let handler = GetProcessExtendedInfosCompletedHandler::create(Box::new(move |hr, coll| {
            if let Ok(mut g) = in_flight_envs().lock() {
                g.remove(&env_key);
            }
            if hr.is_err() {
                return Ok(());
            }
            let Some(collection) = coll else {
                return Ok(());
            };

            let mut parsed: Vec<ProcessExtendedInfo> = Vec::new();
            if browser_pid > 0 {
                parsed.push(ProcessExtendedInfo {
                    pid: browser_pid,
                    kind: "browser".to_string(),
                    frame_urls: Vec::new(),
                });
            }

            // SAFETY: Iterates the WebView2 COM process-info collection delivered to this STA callback.
            unsafe {
                let mut count = 0u32;
                if collection.Count(&mut count).is_ok() {
                    for i in 0..count {
                        let Ok(ext) = collection.GetValueAtIndex(i) else {
                            continue;
                        };
                        let Ok(info) = ext.ProcessInfo() else {
                            continue;
                        };
                        let mut pid_i32 = 0i32;
                        let mut kind = COREWEBVIEW2_PROCESS_KIND_BROWSER;
                        if info.ProcessId(&mut pid_i32).is_err() || pid_i32 <= 0 {
                            continue;
                        }
                        let _ = info.Kind(&mut kind);
                        let pid = pid_i32 as u32;
                        let kind_str = process_kind_to_str(kind).to_string();

                        let mut frame_urls: Vec<String> = Vec::new();
                        if let Ok(frames) = ext.AssociatedFrameInfos() {
                            if let Ok(iter) = frames.GetIterator() {
                                loop {
                                    let mut has_current = BOOL(0);
                                    if iter.HasCurrent(&mut has_current).is_err()
                                        || !has_current.as_bool()
                                    {
                                        break;
                                    }
                                    if let Ok(frame) = iter.GetCurrent() {
                                        let mut src_raw = PWSTR::null();
                                        if frame.Source(&mut src_raw).is_ok() {
                                            let src = take_pwstr(src_raw);
                                            if !src.is_empty() && !frame_urls.contains(&src) {
                                                frame_urls.push(src);
                                            }
                                        }
                                    }
                                    let mut moved = BOOL(0);
                                    if iter.MoveNext(&mut moved).is_err() || !moved.as_bool() {
                                        break;
                                    }
                                }
                            }
                        }

                        if let Some(existing) = parsed.iter_mut().find(|p| p.pid == pid) {
                            for url in frame_urls {
                                if !existing.frame_urls.contains(&url) {
                                    existing.frame_urls.push(url);
                                }
                            }
                        } else {
                            parsed.push(ProcessExtendedInfo {
                                pid,
                                kind: kind_str,
                                frame_urls,
                            });
                        }
                    }
                }
            }

            if !parsed.is_empty() {
                if let Ok(mut cache) = extended_cache().lock() {
                    if cache.len() >= MAX_CACHED_ENVS && !cache.contains_key(&env_key) {
                        if let Some(&evict_key) = cache.keys().next() {
                            cache.remove(&evict_key);
                        }
                    }
                    cache.insert(env_key, parsed);
                }
            }
            Ok(())
        }));

        // SAFETY: Invokes async `GetProcessExtendedInfos` on a live `ICoreWebView2Environment13`.
        unsafe {
            if env13.GetProcessExtendedInfos(&handler).is_err() {
                if let Ok(mut g) = in_flight_envs().lock() {
                    g.remove(&env_key);
                }
            }
        }
    }

    /// Queries `ICoreWebView2Environment13::GetProcessExtendedInfos` (asynchronously updating a
    /// per-environment cache with `AssociatedFrameInfos()` source URLs) and merges with synchronous
    /// `ICoreWebView2Environment8::GetProcessInfos` so callers always receive valid process info.
    pub fn get_webview_process_extended_infos<W: AsWebViewRef + ?Sized>(
        webview: &W,
    ) -> Vec<ProcessExtendedInfo> {
        let sync_pids = get_webview_process_pids(webview);

        let mut env_key_opt: Option<usize> = None;
        // SAFETY: Queries live `ICoreWebView2` / `ICoreWebView2Environment13` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                let mut browser_pid = 0u32;
                let _ = core.BrowserProcessId(&mut browser_pid);
                if let Ok(core2) = core.cast::<ICoreWebView2_2>() {
                    if let Ok(env) = core2.Environment() {
                        let key = env.as_raw() as usize;
                        env_key_opt = Some(key);
                        if let Ok(env13) = env.cast::<ICoreWebView2Environment13>() {
                            trigger_extended_info_refresh(&env13, key, browser_pid);
                        }
                    }
                }
            }
        }

        let cached_for_env: Option<Vec<ProcessExtendedInfo>> = env_key_opt.and_then(|key| {
            extended_cache()
                .lock()
                .ok()
                .and_then(|c| c.get(&key).cloned())
                .filter(|v| !v.is_empty())
        });

        let Some(cached) = cached_for_env else {
            return sync_pids
                .into_iter()
                .map(|(pid, kind)| ProcessExtendedInfo {
                    pid,
                    kind,
                    frame_urls: Vec::new(),
                })
                .collect();
        };

        // Merge synchronous GetProcessInfos (instantaneous for newly spawned PIDs) with cached
        // extended frame URLs for live PIDs only (never re-append exited PIDs from cache).
        super::merge_sync_pids_with_cached_frames(sync_pids, &cached)
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::super::AsWebViewRef;
    use super::ProcessExtendedInfo;
    use std::collections::HashSet;

    pub fn evict_extended_cache_for_env(_env_key: usize) {}
    pub fn prune_extended_cache(_active_env_keys: &HashSet<usize>) {}
    pub fn get_webview_env_key<W: AsWebViewRef + ?Sized>(_webview: &W) -> Option<usize> {
        None
    }
    pub fn get_webview_process_pids<W: AsWebViewRef + ?Sized>(_webview: &W) -> Vec<(u32, String)> {
        Vec::new()
    }
    pub fn get_webview_process_extended_infos<W: AsWebViewRef + ?Sized>(
        _webview: &W,
    ) -> Vec<ProcessExtendedInfo> {
        Vec::new()
    }
}

pub use imp::{
    evict_extended_cache_for_env, get_webview_env_key, get_webview_process_extended_infos,
    prune_extended_cache,
};

#[cfg(test)]
mod tests {
    use super::{merge_sync_pids_with_cached_frames, ProcessExtendedInfo};

    #[test]
    fn merge_sync_pids_enriches_live_pids_and_drops_exited_cached_pids() {
        let sync_pids = vec![(101, "renderer".to_string()), (202, "renderer".to_string())];
        let cached = vec![
            ProcessExtendedInfo {
                pid: 101,
                kind: "renderer".to_string(),
                frame_urls: vec!["https://example.com".to_string()],
            },
            ProcessExtendedInfo {
                pid: 999, // exited PID absent from sync_pids
                kind: "renderer".to_string(),
                frame_urls: vec!["https://exited.example".to_string()],
            },
        ];
        let merged = merge_sync_pids_with_cached_frames(sync_pids, &cached);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].pid, 101);
        assert_eq!(
            merged[0].frame_urls,
            vec!["https://example.com".to_string()]
        );
        assert_eq!(merged[1].pid, 202);
        assert!(merged[1].frame_urls.is_empty());
        assert!(!merged.iter().any(|p| p.pid == 999));
    }
}
