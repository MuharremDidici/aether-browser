//! Proxy discovery record, detached window/live-tab payloads, and temp private-profile helpers.

#[cfg(test)]
use crate::limiter;
use crate::app_runtime::AppRuntime;
use aether_core::models::{CertificateSummary, ChromeLayoutInsets, Tab, Workspace};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use wry::WebView;

pub const ACTIVE_PROXY_FILE: &str = "active-proxy.json";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TabMediaState {
    pub(super) is_pip: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveProxyRecord {
    pub pid: u32,
    pub port: u16,
}

pub fn active_proxy_record_path(data_dir: &Path) -> PathBuf {
    data_dir.join(ACTIVE_PROXY_FILE)
}

pub fn write_active_proxy_record(data_dir: &Path, pid: u32, port: u16) {
    if port == 0 {
        return;
    }
    let rec = ActiveProxyRecord { pid, port };
    if let Ok(json) = serde_json::to_string(&rec) {
        let _ = std::fs::create_dir_all(data_dir);
        let path = active_proxy_record_path(data_dir);
        let tmp = data_dir.join(format!("{ACTIVE_PROXY_FILE}.{pid}.tmp"));
        if std::fs::write(&tmp, json.as_bytes()).is_ok()
            && std::fs::rename(&tmp, &path).is_err()
        {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

#[cfg(test)]
pub fn read_active_proxy_record(data_dir: &Path) -> Option<ActiveProxyRecord> {
    let path = active_proxy_record_path(data_dir);
    let raw = std::fs::read_to_string(path).ok()?;
    let rec = serde_json::from_str::<ActiveProxyRecord>(&raw).ok()?;
    if rec.port == 0 {
        return None;
    }
    Some(rec)
}

pub fn clear_active_proxy_file_if_owned(data_dir: &Path, expected_pid: u32) {
    let path = active_proxy_record_path(data_dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return;
    };
    if let Ok(rec) = serde_json::from_str::<ActiveProxyRecord>(&raw) {
        if rec.pid == expected_pid {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachedWindowPayload {
    pub url: Option<String>,
    pub title: Option<String>,
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_profile_dir: Option<String>,
    pub is_private: Option<bool>,
    pub is_muted: Option<bool>,
    pub zoom_factor: Option<f64>,
    pub scroll_y: Option<u32>,
    pub screen_x: Option<i32>,
    pub screen_y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    #[serde(default)]
    pub size_is_logical: bool,
}

pub(crate) struct PrivateProfileHold {
    pub(crate) dir: PathBuf,
    pub(crate) runtime: Arc<AppRuntime>,
}

impl Drop for PrivateProfileHold {
    fn drop(&mut self) {
        self.runtime.release_private_profile_dir(&self.dir);
    }
}

pub struct DetachedLiveTab {
    pub tab: Tab,
    pub webview: Option<WebView>,
    pub certificate: Option<CertificateSummary>,
    pub(crate) media_state: Option<TabMediaState>,
    pub has_password_form: bool,
    pub workspaces: Vec<Workspace>,
    pub insets: ChromeLayoutInsets,
    #[allow(dead_code)]
    pub private_profile_dir: Option<PathBuf>,
    pub(crate) private_profile_hold: Option<PrivateProfileHold>,
}

/// Validates that a handed-off private WebView2 profile path stays strictly inside
/// the OS temp directory and matches the `AetherBrowserPrivate-` folder naming contract.
#[cfg(test)]
pub(super) fn validate_reusable_private_profile_dir(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    let temp = std::env::temp_dir();
    let canon_temp = std::fs::canonicalize(&temp).unwrap_or(temp);
    let canon_path = std::fs::canonicalize(&path).ok()?;
    if !canon_path.is_dir() || canon_path.parent() != Some(canon_temp.as_path()) {
        return None;
    }
    let name = canon_path.file_name()?.to_str()?;
    if !name.starts_with(limiter::PRIVATE_PROFILE_PREFIX) {
        return None;
    }
    Some(canon_path)
}

pub fn remove_dir_with_retry(dir: PathBuf) {
    if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
        return;
    }
    std::thread::spawn(move || {
        for delay_ms in [150u64, 500, 1500] {
            std::thread::sleep(Duration::from_millis(delay_ms));
            if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
        }
    });
}

/// Bounded synchronous retry removal for shutdown paths where `ControlFlow::Exit`
/// would terminate a detached cleanup thread before WebView2 releases file locks.
pub fn remove_dir_with_retry_sync(dir: &Path) {
    if !dir.exists() || std::fs::remove_dir_all(dir).is_ok() {
        return;
    }
    for delay_ms in [50u64, 100, 200, 300] {
        std::thread::sleep(Duration::from_millis(delay_ms));
        if !dir.exists() || std::fs::remove_dir_all(dir).is_ok() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        clear_active_proxy_file_if_owned, read_active_proxy_record,
        validate_reusable_private_profile_dir, write_active_proxy_record, DetachedWindowPayload,
    };

    #[test]
    fn active_proxy_record_atomic_write_and_pid_guarded_clear() {
        let dir = std::env::temp_dir().join(format!(
            "aether-proxy-rec-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        write_active_proxy_record(&dir, 4242, 47189);
        let rec = read_active_proxy_record(&dir).expect("record written");
        assert_eq!(rec.pid, 4242);
        assert_eq!(rec.port, 47189);

        // Wrong PID must not remove another instance's proxy record
        clear_active_proxy_file_if_owned(&dir, 9999);
        assert!(read_active_proxy_record(&dir).is_some());

        // Owning PID removes cleanly
        clear_active_proxy_file_if_owned(&dir, 4242);
        assert!(read_active_proxy_record(&dir).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detached_window_payload_round_trips_and_validates_private_dir() {
        let payload = DetachedWindowPayload {
            url: Some("https://example.com".into()),
            title: Some("Example".into()),
            workspace_id: Some("ws-work".into()),
            partition: Some("persist:work".into()),
            private_profile_dir: Some("C:\\Temp\\AetherBrowserPrivate-123".into()),
            is_private: Some(false),
            is_muted: Some(true),
            zoom_factor: Some(1.25),
            scroll_y: Some(420),
            screen_x: Some(320),
            screen_y: Some(180),
            width: Some(1280),
            height: Some(820),
            size_is_logical: false,
        };
        let json_str = serde_json::to_string(&payload).unwrap();
        let decoded: DetachedWindowPayload = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.url.as_deref(), Some("https://example.com"));
        assert_eq!(decoded.partition.as_deref(), Some("persist:work"));
        assert_eq!(decoded.scroll_y, Some(420));
        assert_eq!(decoded.is_muted, Some(true));

        let valid_priv = std::env::temp_dir().join(format!(
            "AetherBrowserPrivate-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&valid_priv).unwrap();
        assert!(validate_reusable_private_profile_dir(&valid_priv.to_string_lossy()).is_some());
        let _ = std::fs::remove_dir_all(&valid_priv);

        assert!(validate_reusable_private_profile_dir("").is_none());
        assert!(validate_reusable_private_profile_dir("..").is_none());
        assert!(validate_reusable_private_profile_dir("C:\\Windows\\System32").is_none());
    }
}
