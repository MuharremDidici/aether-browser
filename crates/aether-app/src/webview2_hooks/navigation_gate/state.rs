use aether_shield::{BounceTracker, DEFAULT_BOUNCE_WINDOW_MS};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

pub(super) type LocalFileSlot = Arc<Mutex<Option<String>>>;

const RECENT_BACKGROUND_CLICK_TTL: Duration = Duration::from_millis(900);
pub const DEFAULT_BOUNCE_PURGE_MIN_AGE_MS: u64 = 10_000;
const MAX_RECENT_BOUNCE_ORIGINS: usize = 50;

#[derive(Debug, Default)]
struct BounceTrackerState {
    tracker: BounceTracker,
    total_flagged: u64,
    total_purged: u64,
    recent_flagged: VecDeque<String>,
    protected_origins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BounceTrackerStatus {
    pub pending_count: usize,
    pub total_flagged: u64,
    pub total_purged: u64,
    pub recent_flagged: Vec<String>,
    pub protected_origins: Vec<String>,
    pub window_ms: u64,
}

static BOUNCE_TRACKER: LazyLock<Mutex<BounceTrackerState>> =
    LazyLock::new(|| Mutex::new(BounceTrackerState::default()));

/// Records a top-level HTTP(S) navigation hop in the shared `BounceTracker`.
/// Returns `Some(origin)` when an ungestured intermediate bounce tracker was newly flagged.
pub fn record_bounce_navigation(
    tab_id: &str,
    url: &str,
    now_ms: u64,
    has_user_gesture: bool,
) -> Option<String> {
    let mut guard = BOUNCE_TRACKER.lock().ok()?;
    let flagged = guard
        .tracker
        .record_navigation(tab_id, url, now_ms, has_user_gesture);
    if let Some(ref origin) = flagged {
        guard.total_flagged = guard.total_flagged.saturating_add(1);
        if !guard.recent_flagged.iter().any(|o| o == origin) {
            if guard.recent_flagged.len() >= MAX_RECENT_BOUNCE_ORIGINS {
                guard.recent_flagged.pop_front();
            }
            guard.recent_flagged.push_back(origin.clone());
        }
    }
    flagged
}

/// Marks the active hop in `tab_id` as having received a user gesture.
#[cfg_attr(not(test), allow(dead_code))]
pub fn record_bounce_user_gesture(tab_id: &str, origin_or_url: &str) {
    if let Ok(mut guard) = BOUNCE_TRACKER.lock() {
        guard.tracker.record_user_gesture(tab_id, origin_or_url);
    }
}

/// Removes per-tab bounce tracking state when a tab closes.
pub fn prune_bounce_tab(tab_id: &str) {
    if let Ok(mut guard) = BOUNCE_TRACKER.lock() {
        guard.tracker.prune_tab(tab_id);
    }
}

/// Drains all flagged bounce origins at least `min_age_ms` old and records them as purged.
pub fn take_due_bounce_purges(now_ms: u64, min_age_ms: u64) -> Vec<String> {
    let Ok(mut guard) = BOUNCE_TRACKER.lock() else {
        return Vec::new();
    };
    let due = guard.tracker.drain_purgeable_origins(now_ms, min_age_ms);
    if !due.is_empty() {
        guard.total_purged = guard.total_purged.saturating_add(due.len() as u64);
    }
    due
}

pub fn add_bounce_protected_origin(origin_or_host: &str) {
    let clean = origin_or_host.trim().to_ascii_lowercase();
    if clean.is_empty() {
        return;
    }
    if let Ok(mut guard) = BOUNCE_TRACKER.lock() {
        guard.tracker.add_protected_origin(&clean);
        if !guard.protected_origins.iter().any(|o| o == &clean) {
            guard.protected_origins.push(clean);
            guard.protected_origins.sort();
        }
    }
}

pub fn remove_bounce_protected_origin(origin_or_host: &str) -> bool {
    let clean = origin_or_host.trim().to_ascii_lowercase();
    if clean.is_empty() {
        return false;
    }
    let Ok(mut guard) = BOUNCE_TRACKER.lock() else {
        return false;
    };
    let removed = guard.tracker.remove_protected_origin(&clean);
    guard.protected_origins.retain(|o| o != &clean);
    removed
}

/// Clears all bounce-tracking tabs, pending purges, recent history, counters, and protected origins.
pub fn clear_bounce_tracker() {
    if let Ok(mut guard) = BOUNCE_TRACKER.lock() {
        guard.tracker = BounceTracker::default();
        guard.total_flagged = 0;
        guard.total_purged = 0;
        guard.recent_flagged.clear();
        guard.protected_origins.clear();
    }
}

pub fn bounce_tracker_status() -> BounceTrackerStatus {
    let Ok(guard) = BOUNCE_TRACKER.lock() else {
        return BounceTrackerStatus {
            pending_count: 0,
            total_flagged: 0,
            total_purged: 0,
            recent_flagged: Vec::new(),
            protected_origins: Vec::new(),
            window_ms: DEFAULT_BOUNCE_WINDOW_MS,
        };
    };
    BounceTrackerStatus {
        pending_count: guard.tracker.pending_purge_count(),
        total_flagged: guard.total_flagged,
        total_purged: guard.total_purged,
        recent_flagged: guard.recent_flagged.iter().cloned().collect(),
        protected_origins: guard.protected_origins.clone(),
        window_ms: DEFAULT_BOUNCE_WINDOW_MS,
    }
}

static TAB_WORKSPACE_IDS: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static TAB_LOCAL_FILE_SLOTS: LazyLock<Mutex<HashMap<String, LocalFileSlot>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static RECENT_BACKGROUND_LINK_CLICKS: LazyLock<Mutex<HashMap<String, (bool, Instant)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn record_recent_background_link_click(tab_id: &str, shift_held: bool) {
    record_recent_background_link_click_at(tab_id, shift_held, Instant::now());
}

pub(crate) fn record_recent_background_link_click_at(tab_id: &str, shift_held: bool, now: Instant) {
    if tab_id.is_empty() {
        return;
    }
    if let Ok(mut map) = RECENT_BACKGROUND_LINK_CLICKS.lock() {
        map.retain(|_, (_, ts)| now.saturating_duration_since(*ts) <= RECENT_BACKGROUND_CLICK_TTL);
        map.insert(tab_id.to_string(), (shift_held, now));
    }
}

pub fn take_recent_background_link_click(tab_id: &str) -> Option<bool> {
    take_recent_background_link_click_at(tab_id, Instant::now())
}

pub(crate) fn take_recent_background_link_click_at(tab_id: &str, now: Instant) -> Option<bool> {
    if tab_id.is_empty() {
        return None;
    }
    let entry = RECENT_BACKGROUND_LINK_CLICKS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(tab_id));
    entry.and_then(|(shift_held, recorded_at)| {
        if now.saturating_duration_since(recorded_at) <= RECENT_BACKGROUND_CLICK_TTL {
            Some(shift_held)
        } else {
            None
        }
    })
}

pub fn clear_recent_background_link_click(tab_id: &str) {
    if tab_id.is_empty() {
        return;
    }
    if let Ok(mut map) = RECENT_BACKGROUND_LINK_CLICKS.lock() {
        map.remove(tab_id);
    }
}

pub fn register_tab_workspace_id(tab_id: &str, workspace_id: &str) {
    if let Ok(mut map) = TAB_WORKSPACE_IDS.lock() {
        map.insert(tab_id.to_string(), workspace_id.to_string());
    }
}

pub fn workspace_id_for_tab(tab_id: &str) -> Option<String> {
    TAB_WORKSPACE_IDS
        .lock()
        .ok()
        .and_then(|map| map.get(tab_id).cloned())
}

pub fn unregister_tab_workspace_id(tab_id: &str) {
    if let Ok(mut map) = TAB_WORKSPACE_IDS.lock() {
        map.remove(tab_id);
    }
}

pub fn get_or_create_local_file_slot(
    tab_id: &str,
    initial: Option<String>,
) -> Arc<Mutex<Option<String>>> {
    let slot = TAB_LOCAL_FILE_SLOTS
        .lock()
        .ok()
        .map(|mut map| {
            Arc::clone(
                map.entry(tab_id.to_string())
                    .or_insert_with(|| Arc::new(Mutex::new(None))),
            )
        })
        .unwrap_or_else(|| Arc::new(Mutex::new(None)));
    if let Some(val) = initial {
        if let Ok(mut g) = slot.lock() {
            *g = Some(val);
        }
    }
    slot
}

pub fn set_allowed_local_file_for_tab(tab_id: &str, url: Option<String>) {
    let slot = get_or_create_local_file_slot(tab_id, None);
    if let Ok(mut g) = slot.lock() {
        *g = url;
    };
}

/// Resets the allowed `file://` URI for an existing tab slot without removing the shared `Arc`,
/// so active `NavigationStarting` closures immediately lose local-file permission on `http(s):` nav.
pub fn reset_allowed_local_file_for_tab(tab_id: &str) {
    let existing = TAB_LOCAL_FILE_SLOTS
        .lock()
        .ok()
        .and_then(|map| map.get(tab_id).cloned());
    if let Some(slot) = existing {
        if let Ok(mut g) = slot.lock() {
            *g = None;
        }
    }
}

pub fn clear_allowed_local_file_for_tab(tab_id: &str) {
    let removed = TAB_LOCAL_FILE_SLOTS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(tab_id));
    if let Some(slot) = removed {
        if let Ok(mut g) = slot.lock() {
            *g = None;
        }
    }
}

#[cfg(test)]
mod bounce_clear_tests {
    use super::{
        add_bounce_protected_origin, bounce_tracker_status, clear_bounce_tracker,
        record_bounce_navigation,
    };

    #[test]
    fn clear_bounce_tracker_resets_counters_recent_tabs_pending_and_protected() {
        clear_bounce_tracker();
        add_bounce_protected_origin("auth.example.com");
        let _ = record_bounce_navigation("t-clear-1", "https://a.example/", 1_000, false);
        let _ = record_bounce_navigation("t-clear-1", "https://tracker.example/", 1_100, false);
        let _ = record_bounce_navigation("t-clear-1", "https://dest.example/", 1_200, false);

        clear_bounce_tracker();
        let status = bounce_tracker_status();
        assert_eq!(status.pending_count, 0);
        assert_eq!(status.total_flagged, 0);
        assert_eq!(status.total_purged, 0);
        assert!(status.recent_flagged.is_empty());
        assert!(status.protected_origins.is_empty());
    }
}
