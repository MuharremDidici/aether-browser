#[cfg(any(target_os = "windows", test))]
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::sync::{LazyLock, Mutex};
#[cfg(any(target_os = "windows", test))]
use std::time::{Duration, Instant};
#[cfg(target_os = "windows")]
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Deferral, ICoreWebView2NewWindowRequestedEventArgs,
};

#[cfg(any(target_os = "windows", test))]
const MAX_PENDING_OAUTH_POPUPS: usize = 64;
#[cfg(any(target_os = "windows", test))]
const PENDING_OAUTH_POPUP_TTL: Duration = Duration::from_secs(300);

#[cfg(any(target_os = "windows", test))]
struct TimedEntry<T> {
    created_at: Instant,
    value: T,
}

#[cfg(any(target_os = "windows", test))]
fn evict_expired_and_overflow<T>(
    map: &mut HashMap<String, TimedEntry<T>>,
    max_entries: usize,
    ttl: Duration,
    now: Instant,
) -> Vec<T> {
    let mut evicted = Vec::new();
    let expired_keys: Vec<String> = map
        .iter()
        .filter(|(_, entry)| now.saturating_duration_since(entry.created_at) >= ttl)
        .map(|(k, _)| k.clone())
        .collect();
    for key in expired_keys {
        if let Some(entry) = map.remove(&key) {
            evicted.push(entry.value);
        }
    }
    while map.len() >= max_entries {
        let Some(oldest_key) = map
            .iter()
            .min_by_key(|(_, entry)| entry.created_at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        if let Some(entry) = map.remove(&oldest_key) {
            evicted.push(entry.value);
        }
    }
    evicted
}

#[cfg(target_os = "windows")]
struct PendingOAuthPopup {
    source_tab_id: String,
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

#[cfg(target_os = "windows")]
// SAFETY: WebView2 COM pointers belong to the UI STA thread and are only resolved/cancelled
// on the UI thread event loop.
unsafe impl Send for PendingOAuthPopup {}

#[cfg(target_os = "windows")]
static PENDING_OAUTH_POPUPS: LazyLock<Mutex<HashMap<String, TimedEntry<PendingOAuthPopup>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(target_os = "windows")]
fn cancel_oauth_popups(entries: Vec<PendingOAuthPopup>) {
    for entry in entries {
        // SAFETY: Cancels deferred WebView2 popup requests on the UI STA thread that owns them.
        unsafe {
            let _ = entry.args.SetHandled(true);
            let _ = entry.deferral.Complete();
        }
    }
}

#[cfg(target_os = "windows")]
pub(super) fn store_pending_oauth_popup(
    request_id: String,
    source_tab_id: String,
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
) -> bool {
    let now = Instant::now();
    let (stored, evicted) = match PENDING_OAUTH_POPUPS.lock() {
        Ok(mut map) => {
            let evicted = evict_expired_and_overflow(
                &mut map,
                MAX_PENDING_OAUTH_POPUPS,
                PENDING_OAUTH_POPUP_TTL,
                now,
            );
            map.insert(
                request_id,
                TimedEntry {
                    created_at: now,
                    value: PendingOAuthPopup {
                        source_tab_id,
                        args,
                        deferral,
                    },
                },
            );
            (true, evicted)
        }
        Err(_) => (false, Vec::new()),
    };
    cancel_oauth_popups(evicted);
    stored
}

#[cfg(target_os = "windows")]
pub fn complete_oauth_popup(request_id: &str, core_webview: Option<&ICoreWebView2>) -> bool {
    let now = Instant::now();
    let (pending, expired) = match PENDING_OAUTH_POPUPS.lock() {
        Ok(mut map) => {
            let expired_keys: Vec<String> = map
                .iter()
                .filter(|(_, entry)| {
                    now.saturating_duration_since(entry.created_at) >= PENDING_OAUTH_POPUP_TTL
                })
                .map(|(k, _)| k.clone())
                .collect();
            let mut expired = Vec::new();
            for key in expired_keys {
                if let Some(entry) = map.remove(&key) {
                    expired.push(entry.value);
                }
            }
            let pending = map.remove(request_id).map(|e| e.value);
            (pending, expired)
        }
        Err(_) => (None, Vec::new()),
    };
    cancel_oauth_popups(expired);
    let Some(entry) = pending else {
        return false;
    };
    // SAFETY: `entry.args` and `entry.deferral` are valid WebView2 COM objects captured
    // on the UI STA thread, and `complete_oauth_popup` is invoked on the same UI STA thread.
    unsafe {
        let mut attached = false;
        if let Some(core) = core_webview {
            if entry.args.SetNewWindow(core).is_ok() {
                attached = true;
            }
        }
        let _ = entry.args.SetHandled(true);
        let _ = entry.deferral.Complete();
        attached
    }
}

#[cfg(target_os = "windows")]
pub fn cancel_pending_oauth_popups_for_tab(tab_id: &str) {
    let cancelled: Vec<PendingOAuthPopup> = PENDING_OAUTH_POPUPS
        .lock()
        .ok()
        .map(|mut map| {
            let ids: Vec<String> = map
                .iter()
                .filter(|(_, p)| p.value.source_tab_id == tab_id)
                .map(|(k, _)| k.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| map.remove(&id).map(|e| e.value))
                .collect()
        })
        .unwrap_or_default();
    cancel_oauth_popups(cancelled);
}

#[cfg(not(target_os = "windows"))]
pub fn complete_oauth_popup(_request_id: &str, _core_webview: Option<&()>) -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn cancel_pending_oauth_popups_for_tab(_tab_id: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_popup_map_enforces_cap_and_ttl_eviction() {
        let mut map: HashMap<String, TimedEntry<u32>> = HashMap::new();
        let t0 = Instant::now();
        for i in 0..MAX_PENDING_OAUTH_POPUPS as u32 {
            let evicted = evict_expired_and_overflow(
                &mut map,
                MAX_PENDING_OAUTH_POPUPS,
                PENDING_OAUTH_POPUP_TTL,
                t0 + Duration::from_secs(i as u64),
            );
            assert!(evicted.is_empty());
            map.insert(
                format!("req-{i}"),
                TimedEntry {
                    created_at: t0 + Duration::from_secs(i as u64),
                    value: i,
                },
            );
        }
        assert_eq!(map.len(), MAX_PENDING_OAUTH_POPUPS);

        // Inserting one more evicts the oldest entry (0).
        let evicted = evict_expired_and_overflow(
            &mut map,
            MAX_PENDING_OAUTH_POPUPS,
            PENDING_OAUTH_POPUP_TTL,
            t0 + Duration::from_secs(100),
        );
        assert_eq!(evicted, vec![0]);

        // Advancing past TTL evicts all remaining expired entries.
        let expired = evict_expired_and_overflow(
            &mut map,
            MAX_PENDING_OAUTH_POPUPS,
            PENDING_OAUTH_POPUP_TTL,
            t0 + PENDING_OAUTH_POPUP_TTL + Duration::from_secs(100),
        );
        assert_eq!(expired.len(), MAX_PENDING_OAUTH_POPUPS - 1);
        assert!(map.is_empty());
    }
}
