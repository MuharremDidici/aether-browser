use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

pub(super) type LocalFileSlot = Arc<Mutex<Option<String>>>;

const RECENT_BACKGROUND_CLICK_TTL: Duration = Duration::from_millis(900);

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
