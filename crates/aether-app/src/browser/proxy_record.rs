//! Proxy discovery record, detached window/live-tab payloads, and temp private-profile helpers.

use aether_core::models::{CertificateSummary, ChromeLayoutInsets, Tab, Workspace};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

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
        if std::fs::write(&tmp, json.as_bytes()).is_ok() && std::fs::rename(&tmp, &path).is_err() {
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
    pub pwa_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition: Option<String>,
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

pub struct DetachedLiveTab {
    pub tab: Tab,
    pub webview: Option<super::TabWebView>,
    pub certificate: Option<CertificateSummary>,
    pub(crate) media_state: Option<TabMediaState>,
    pub has_password_form: bool,
    pub proxy_port: u16,
    pub workspaces: Vec<Workspace>,
    pub insets: ChromeLayoutInsets,
}

pub fn remove_dir_with_retry(dir: PathBuf) {
    if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
        return;
    }
    let dir_label = dir.display().to_string();
    if let Err(err) = super::bg_pool::shared_bg_io_pool().submit(move || {
        for delay_ms in [150u64, 500, 1500] {
            std::thread::sleep(Duration::from_millis(delay_ms));
            if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
        }
    }) {
        eprintln!("[aether-proxy] failed to queue dir cleanup for '{dir_label}': {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        clear_active_proxy_file_if_owned, read_active_proxy_record, write_active_proxy_record,
        DetachedWindowPayload,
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
    fn detached_window_payload_round_trips_with_pwa_id() {
        let payload = DetachedWindowPayload {
            url: Some("https://example.com".into()),
            title: Some("Example".into()),
            workspace_id: Some("ws-work".into()),
            pwa_id: Some("pwa-123".into()),
            partition: Some("persist:work".into()),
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
        assert_eq!(decoded.pwa_id.as_deref(), Some("pwa-123"));
        assert_eq!(decoded.scroll_y, Some(420));
        assert_eq!(decoded.is_muted, Some(true));
    }
}
