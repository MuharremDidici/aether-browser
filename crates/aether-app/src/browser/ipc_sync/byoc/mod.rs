//! BYOC folder-backed CRDT sync tier config, path validation, DPAPI replica persistence,
//! and bundle file dialog helpers.

mod sync_ops;

use crate::events::UserEvent;
use aether_core::byoc_sync::{ByocFolderProvider, SyncV2ReplicaState};
use aether_core::secrets::{decrypt_secret_bytes_with_entropy, encrypt_secret_bytes_with_entropy};
use aether_core::storage::harden_sensitive_file;
use aether_core::sync::{SyncLocalState, SyncStatus};
use aether_vault::Zeroizing;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tao::window::WindowId;

#[cfg(test)]
pub(crate) use sync_ops::{run_byoc_folder_sync_core, run_byoc_sync_core, run_relay_v2_sync_core};
pub(crate) use sync_ops::{run_byoc_sync_core_with_ctx, run_relay_v2_sync_core_with_ctx};

const SYNC_BYOC_MAGIC_PREFIX: &str = "AETHERSYNCBYOC1:";
const SYNC_BYOC_DPAPI_ENTROPY: &[u8] = b"aether-sync:byoc-replica-v2";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct SyncTierConfig {
    #[serde(default)]
    pub(super) tier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) byoc_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) byoc_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_allow_loopback_http: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pairing_room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pairing_mode: Option<String>,
    /// DPAPI-sealed initiator room token for completing X25519 pairing (never exposed over IPC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_pairing_room_token: Option<String>,
    /// DPAPI-sealed initiator 80-bit pairing secret (never sent to relay, never exposed over IPC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_pairing_secret: Option<String>,
    /// DPAPI-sealed initiator ephemeral X25519 secret key (32 bytes hex).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_pairing_sk_a: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pairing_expires_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_last_delta_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_checkpoint_etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay_last_send_tab_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) webdav_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) webdav_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_webdav_password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) encrypted_webdav_token: Option<String>,
}

impl SyncTierConfig {
    pub(super) fn clear_pending_pairing_secrets(&mut self) {
        self.encrypted_pairing_room_token = None;
        self.encrypted_pairing_secret = None;
        self.encrypted_pairing_sk_a = None;
        self.pairing_expires_at_ms = None;
    }
}

pub(super) fn load_sync_tier_config(data_dir: &Path) -> SyncTierConfig {
    let path = data_dir.join("sync_tier.json");
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<SyncTierConfig>(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn save_sync_tier_config(data_dir: &Path, cfg: &SyncTierConfig) -> Result<(), String> {
    let path = data_dir.join("sync_tier.json");
    let bytes = serde_json::to_vec_pretty(cfg)
        .map_err(|e| format!("Failed to serialize sync tier config: {e}"))?;
    aether_core::storage::write_bytes_atomic(&path, &bytes)
        .map_err(|e| format!("Failed to persist sync tier config: {e}"))?;
    if let Err(err) = harden_sensitive_file(&path) {
        eprintln!(
            "[aether-sync] warning: could not harden ACL on {}: {err}",
            path.display()
        );
    }
    Ok(())
}

pub(super) fn resolve_tier1_relay_url(
    tier_cfg: &SyncTierConfig,
    state: &SyncLocalState,
    url_override: Option<&str>,
) -> Option<String> {
    url_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            tier_cfg
                .relay_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        })
        .or_else(|| {
            if tier_cfg.tier == "tier1-spake2" {
                state
                    .endpoint_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            } else {
                None
            }
        })
}

pub(super) fn is_tier_auto_sync_ready(state: &SyncLocalState, tier_cfg: &SyncTierConfig) -> bool {
    if !state.auto_sync_enabled || !state.has_key_configured() {
        return false;
    }
    match tier_cfg.tier.as_str() {
        "tier1-spake2" => resolve_tier1_relay_url(tier_cfg, state, None).is_some(),
        "tier2-byoc" => {
            let is_webdav = tier_cfg
                .byoc_provider
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case("webdav"));
            if is_webdav {
                tier_cfg
                    .webdav_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty())
                    || tier_cfg
                        .byoc_path
                        .as_deref()
                        .is_some_and(|p| p.trim().starts_with("https://"))
            } else {
                tier_cfg
                    .byoc_path
                    .as_deref()
                    .is_some_and(|p| !p.trim().is_empty())
                    || resolve_byoc_provider_hint(tier_cfg.byoc_provider.as_deref()).is_some()
            }
        }
        _ => state.has_endpoint_configured(),
    }
}

pub(super) fn enrich_sync_status_json(data_dir: &Path, status: &SyncStatus) -> Value {
    let mut val = json!(status);
    let tier_cfg = load_sync_tier_config(data_dir);
    if let Some(obj) = val.as_object_mut() {
        if !tier_cfg.tier.is_empty() {
            obj.insert("tier".to_string(), json!(tier_cfg.tier));
        }
        if let Some(ref p) = tier_cfg.byoc_provider {
            obj.insert("byocProvider".to_string(), json!(p));
        }
        if let Some(ref path) = tier_cfg.byoc_path {
            obj.insert("byocPath".to_string(), json!(path));
        }
        if let Some(ref relay_url) = tier_cfg.relay_url {
            obj.insert("relayUrl".to_string(), json!(relay_url));
        }
        if let Some(allow_loopback) = tier_cfg.relay_allow_loopback_http {
            obj.insert("relayAllowLoopbackHttp".to_string(), json!(allow_loopback));
        }
        if let Some(ref room_id) = tier_cfg.pairing_room_id {
            obj.insert("pairingRoomId".to_string(), json!(room_id));
        }
        if let Some(ref mode) = tier_cfg.pairing_mode {
            obj.insert("pairingMode".to_string(), json!(mode));
        }
        if let Some(ref webdav_url) = tier_cfg.webdav_url {
            obj.insert("webdavUrl".to_string(), json!(webdav_url));
        }
        if let Some(ref webdav_username) = tier_cfg.webdav_username {
            obj.insert("webdavUsername".to_string(), json!(webdav_username));
        }
        obj.insert(
            "hasWebdavPassword".to_string(),
            json!(tier_cfg
                .encrypted_webdav_password
                .as_deref()
                .is_some_and(|s| !s.is_empty())),
        );
        obj.insert(
            "hasWebdavToken".to_string(),
            json!(tier_cfg
                .encrypted_webdav_token
                .as_deref()
                .is_some_and(|s| !s.is_empty())),
        );
    }
    val
}

pub(super) fn emit_sync_status_event_enriched(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<WindowId>,
    data_dir: &Path,
    status: &SyncStatus,
) {
    if let Some(wid) = window_id {
        let _ = proxy.send_event(UserEvent::EmitEvent {
            window_id: wid,
            channel: "event:sync-status-updated".to_string(),
            payload: enrich_sync_status_json(data_dir, status),
        });
    }
}

pub(super) fn resolve_byoc_provider_hint(provider: Option<&str>) -> Option<PathBuf> {
    let mapped = match provider.map(|p| p.trim().to_ascii_lowercase()).as_deref() {
        Some("onedrive") => Some(ByocFolderProvider::OneDrive),
        Some("gdrive") => Some(ByocFolderProvider::GoogleDriveDesktop),
        Some("icloud") => Some(ByocFolderProvider::ICloudDrive),
        Some("dropbox") => Some(ByocFolderProvider::Dropbox),
        Some("nas") => Some(ByocFolderProvider::NasOrCustom),
        _ => None,
    }?;
    mapped.default_folder_hint()
}

pub(super) fn is_unc_or_device_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    let norm = trimmed.replace('/', "\\");
    let lower = norm.to_ascii_lowercase();
    lower.starts_with("\\\\")
        || lower.starts_with("\\??\\")
        || lower.starts_with("\\\\?\\globalroot\\")
        || lower.starts_with("\\\\?\\unc\\")
        || lower.starts_with("\\\\.\\")
}

/// Validates a renderer-supplied local filesystem path BEFORE any filesystem syscall (`exists`,
/// `create_dir_all`, `open`, `metadata`): rejects empty/NUL, `..` traversal, and UNC/device paths.
pub(super) fn validate_safe_local_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("Path is empty or invalid".to_string());
    }
    if is_unc_or_device_path(trimmed) {
        return Err("UNC and device paths are not allowed for sync storage".to_string());
    }
    let path = PathBuf::from(trimmed);
    for comp in path.components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err("Path must not contain parent '..' segments".to_string());
        }
        #[cfg(windows)]
        if let std::path::Component::Prefix(pref) = comp {
            if matches!(
                pref.kind(),
                std::path::Prefix::UNC(_, _)
                    | std::path::Prefix::VerbatimUNC(_, _)
                    | std::path::Prefix::DeviceNS(_)
                    | std::path::Prefix::Verbatim(_)
            ) {
                return Err("UNC and device paths are not allowed for sync storage".to_string());
            }
        }
    }
    Ok(path)
}

pub(super) fn validate_byoc_folder_path(raw: &str) -> Result<PathBuf, String> {
    let path = validate_safe_local_path(raw)?;
    if !path.is_absolute() {
        return Err("BYOC folder path must be an absolute directory path".to_string());
    }
    if !path.exists() {
        std::fs::create_dir_all(&path)
            .map_err(|e| format!("Failed to create BYOC folder {}: {e}", path.display()))?;
    } else if !path.is_dir() {
        return Err(format!("BYOC path {} is not a directory", path.display()));
    }
    Ok(path)
}

fn byoc_dpapi_entropy(data_dir: &Path, namespace_id: &str) -> Vec<u8> {
    let dir_norm = data_dir.to_string_lossy().to_ascii_lowercase();
    format!("aether-sync:byoc-replica-v2:{dir_norm}:{namespace_id}").into_bytes()
}

pub(super) fn load_or_init_byoc_replica(
    data_dir: &Path,
    namespace_id: &str,
    device_id: &str,
) -> Result<SyncV2ReplicaState, String> {
    let replica_path = data_dir.join("sync_v2_byoc.json");
    if let Ok(raw) = std::fs::read_to_string(&replica_path) {
        let trimmed = raw.trim();
        if let Some(b64_payload) = trimmed.strip_prefix(SYNC_BYOC_MAGIC_PREFIX) {
            if let Ok(sealed_bytes) = B64.decode(b64_payload.trim()) {
                if let Ok(sealed_str) = std::str::from_utf8(&sealed_bytes) {
                    let scoped_entropy = byoc_dpapi_entropy(data_dir, namespace_id);
                    if let Ok(plain_bytes) =
                        decrypt_secret_bytes_with_entropy(sealed_str, &scoped_entropy)
                            .map(Zeroizing::new)
                    {
                        if let Ok(existing) =
                            serde_json::from_slice::<SyncV2ReplicaState>(&plain_bytes)
                        {
                            if existing.namespace_id == namespace_id {
                                return Ok(existing);
                            }
                        }
                    }
                    // Transparent migration from legacy static-entropy DPAPI envelope.
                    if let Ok(plain_bytes) =
                        decrypt_secret_bytes_with_entropy(sealed_str, SYNC_BYOC_DPAPI_ENTROPY)
                            .map(Zeroizing::new)
                    {
                        if let Ok(existing) =
                            serde_json::from_slice::<SyncV2ReplicaState>(&plain_bytes)
                        {
                            if existing.namespace_id == namespace_id {
                                if let Err(err) = save_byoc_replica(data_dir, &existing) {
                                    eprintln!("[aether-sync] warning: failed to migrate BYOC replica: {err}");
                                }
                                return Ok(existing);
                            }
                        }
                    }
                }
            }
        } else if trimmed.starts_with('{') {
            // Transparent backward-compatible read migration from legacy plaintext JSON.
            if let Ok(existing) = serde_json::from_str::<SyncV2ReplicaState>(trimmed) {
                if existing.namespace_id == namespace_id {
                    if let Err(err) = save_byoc_replica(data_dir, &existing) {
                        eprintln!(
                            "[aether-sync] warning: failed to migrate legacy BYOC replica: {err}"
                        );
                    }
                    return Ok(existing);
                }
            }
        }
    }
    SyncV2ReplicaState::new(namespace_id, device_id)
}

pub(super) fn save_byoc_replica(
    data_dir: &Path,
    replica: &SyncV2ReplicaState,
) -> Result<(), String> {
    let replica_path = data_dir.join("sync_v2_byoc.json");
    let json_bytes = Zeroizing::new(
        serde_json::to_vec_pretty(replica)
            .map_err(|e| format!("Failed to serialize BYOC replica state: {e}"))?,
    );
    let entropy = byoc_dpapi_entropy(data_dir, &replica.namespace_id);
    let sealed = Zeroizing::new(encrypt_secret_bytes_with_entropy(&json_bytes, &entropy)?);
    let payload = Zeroizing::new(format!(
        "{SYNC_BYOC_MAGIC_PREFIX}{}",
        B64.encode(sealed.as_bytes())
    ));
    aether_core::storage::write_bytes_atomic(&replica_path, payload.as_bytes())
        .map_err(|e| format!("Failed to persist BYOC replica state: {e}"))?;
    if let Err(err) = harden_sensitive_file(&replica_path) {
        eprintln!(
            "[aether-sync] warning: could not harden ACL on {}: {err}",
            replica_path.display()
        );
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn pick_sync_bundle_path(save: bool, initial_dir: Option<&Path>) -> Option<PathBuf> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let mut file_buf: Vec<u16> = if save {
        "aether-sync-backup.aethersync".encode_utf16().collect()
    } else {
        Vec::new()
    };
    file_buf.truncate(4095);
    file_buf.resize(4096, 0);

    let dir_str = initial_dir
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut dir_wide: Vec<u16> = dir_str.encode_utf16().collect();
    dir_wide.push(0);

    let filter_wide: Vec<u16> =
        "Aether Sync Bundle (*.aethersync)\0*.aethersync\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
    let def_ext_wide: Vec<u16> = "aethersync\0".encode_utf16().collect();

    let flags = if save {
        OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST
    } else {
        OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
    };

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND::default(),
        lpstrFilter: PCWSTR(filter_wide.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrInitialDir: if dir_str.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(dir_wide.as_ptr())
        },
        lpstrDefExt: PCWSTR(def_ext_wide.as_ptr()),
        Flags: flags,
        ..Default::default()
    };

    // SAFETY: `ofn` is fully initialized with valid `lStructSize`, NUL-terminated UTF-16
    // pointers (`filter_wide`, `dir_wide`, `def_ext_wide`) and a writable `file_buf` buffer
    // that all outlive the synchronous Win32 common file dialog call.
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn).as_bool()
        } else {
            GetOpenFileNameW(&mut ofn).as_bool()
        }
    };
    if !ok {
        return None;
    }
    let end = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    let chosen = String::from_utf16_lossy(&file_buf[..end]);
    let trimmed = chosen.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

#[cfg(not(windows))]
pub(super) fn pick_sync_bundle_path(_save: bool, _initial_dir: Option<&Path>) -> Option<PathBuf> {
    None
}
