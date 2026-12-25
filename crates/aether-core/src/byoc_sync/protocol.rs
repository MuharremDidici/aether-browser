use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::PathBuf;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::sync::{
    constant_time_eq, derive_sync_format_key, is_safe_synced_url,
    sanitize_delta_v2_fields_with_private_workspaces, sanitize_snapshot_on_import,
    sanitize_synced_favicon, BookmarkNode, BookmarkNodeKind, HlcTimestamp, SendTabPayload,
    SyncedExtensionManifest, SyncedNote, SyncedPasskeyEntry, SyncedSpaceRule, SyncedTask,
    SyncedVaultEntry, MAX_SYNC_BUNDLE_BYTES, SYNC_KEY_LEN, SYNC_NONCE_LEN,
};

pub const BYOC_ROOT_DIR: &str = "AetherSyncV2";
pub const BYOC_DELTAS_DIR: &str = "deltas";
pub const BYOC_CHECKPOINTS_DIR: &str = "checkpoints";
pub const BYOC_DELTA_EXT: &str = ".delta.enc";
pub const BYOC_CHECKPOINT_EXT: &str = ".ckpt.enc";
pub const BYOC_CHECKPOINT_MAGIC: &[u8; 4] = b"AEC2";
pub const BYOC_CHECKPOINT_VERSION: u32 = 2;

/// Supported local-folder cloud providers for [`ByocFsTransport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ByocFolderProvider {
    OneDrive,
    GoogleDriveDesktop,
    ICloudDrive,
    Dropbox,
    NasOrCustom,
}

impl ByocFolderProvider {
    /// Returns a best-effort default local sync root directory for known desktop cloud clients.
    pub fn default_folder_hint(self) -> Option<PathBuf> {
        let home = dirs::home_dir()?;
        match self {
            Self::OneDrive => std::env::var_os("OneDrive")
                .map(PathBuf::from)
                .or_else(|| Some(home.join("OneDrive")))
                .map(|p| p.join("Apps").join("Aether")),
            Self::GoogleDriveDesktop => Some(home.join("Google Drive").join("Aether")),
            Self::ICloudDrive => {
                #[cfg(target_os = "macos")]
                {
                    Some(
                        home.join("Library")
                            .join("Mobile Documents")
                            .join("com~apple~CloudDocs")
                            .join("Aether"),
                    )
                }
                #[cfg(not(target_os = "macos"))]
                {
                    Some(home.join("iCloudDrive").join("Aether"))
                }
            }
            Self::Dropbox => Some(home.join("Dropbox").join("Apps").join("Aether")),
            Self::NasOrCustom => None,
        }
    }
}

/// Validates a single BYOC path segment (`device_id`, filename, etc.) against traversal or OS hazards.
pub(super) fn validate_segment(seg: &str, label: &str) -> Result<String, String> {
    let trimmed = seg.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.len() > 160
        || trimmed.ends_with('.')
        || trimmed.contains(['/', '\\', '\0', ':', '*', '?', '"', '<', '>', '|'])
        || trimmed.chars().any(char::is_control)
    {
        return Err(format!("Invalid {label} segment for BYOC sync"));
    }
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed)
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "CONIN$"
            | "CONOUT$"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CLOCK$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Err(format!("Reserved Windows name rejected for BYOC {label}"));
    }
    Ok(trimmed.to_string())
}

/// Formats an [`HlcTimestamp`] for safe lexicographically ordered filenames (`<physical_ms>_<logical>`).
pub fn format_hlc_filename_part(hlc: &HlcTimestamp) -> String {
    format!("{:013}_{:06}", hlc.physical_ms, hlc.logical)
}

/// Builds the canonical conflict-free append-only delta relative path:
/// `AetherSyncV2/deltas/<device_id>/<hlc>-<seq>.delta.enc`.
pub fn format_byoc_delta_rel_path(
    device_id: &str,
    hlc: &HlcTimestamp,
    seq: u64,
) -> Result<String, String> {
    let dev = validate_segment(device_id, "device_id")?;
    let hlc_part = format_hlc_filename_part(hlc);
    Ok(format!(
        "{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}/{dev}/{hlc_part}-{seq:012}{BYOC_DELTA_EXT}"
    ))
}

/// Builds the canonical checkpoint relative path:
/// `AetherSyncV2/checkpoints/<hlc>-<device_id>.ckpt.enc`.
pub fn format_byoc_checkpoint_rel_path(
    device_id: &str,
    hlc: &HlcTimestamp,
) -> Result<String, String> {
    let dev = validate_segment(device_id, "device_id")?;
    let hlc_part = format_hlc_filename_part(hlc);
    Ok(format!(
        "{BYOC_ROOT_DIR}/{BYOC_CHECKPOINTS_DIR}/{hlc_part}-{dev}{BYOC_CHECKPOINT_EXT}"
    ))
}

pub(super) fn normalize_and_validate_rel_path(rel_path: &str) -> Result<Vec<String>, String> {
    let trimmed = rel_path.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("Invalid BYOC relative path".to_string());
    }
    let parts: Vec<String> = trimmed.split('/').map(str::to_string).collect();
    if parts.len() < 3 || parts[0] != BYOC_ROOT_DIR {
        return Err("BYOC path must reside under AetherSyncV2/".to_string());
    }
    for part in &parts {
        validate_segment(part, "path")?;
    }
    let is_delta = parts.len() == 4
        && parts[1] == BYOC_DELTAS_DIR
        && parts[3].ends_with(BYOC_DELTA_EXT)
        && !parts[3].starts_with('.');
    let is_ckpt = parts.len() == 3
        && parts[1] == BYOC_CHECKPOINTS_DIR
        && parts[2].ends_with(BYOC_CHECKPOINT_EXT)
        && !parts[2].starts_with('.');
    if !is_delta && !is_ckpt {
        return Err(format!("Unsupported BYOC object path: {rel_path}"));
    }
    Ok(parts)
}

/// Encrypted checkpoint payload stored under `AetherSyncV2/checkpoints/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCheckpointV2 {
    pub version: u32,
    pub namespace_id: String,
    pub created_by_device_id: String,
    pub hlc: HlcTimestamp,
    pub compacted_deltas: BTreeSet<String>,
    pub bookmark_nodes: BTreeMap<String, BookmarkNode>,
    pub vault_entries: BTreeMap<String, SyncedVaultEntry>,
    pub passkeys: BTreeMap<String, SyncedPasskeyEntry>,
    pub notes: BTreeMap<String, SyncedNote>,
    pub tasks: BTreeMap<String, SyncedTask>,
    pub space_rules: BTreeMap<String, SyncedSpaceRule>,
    pub extensions: BTreeMap<String, SyncedExtensionManifest>,
    pub send_tab_inbox: BTreeMap<String, SendTabPayload>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<crate::sync::SyncSnapshot>,
}

fn build_checkpoint_v2_aad(ckpt: &SyncCheckpointV2) -> Vec<u8> {
    format!(
        "aether-sync:checkpoint-v2:{}:{}:{}:{}:{}:{}",
        ckpt.namespace_id.len(),
        ckpt.namespace_id,
        ckpt.created_by_device_id.len(),
        ckpt.created_by_device_id,
        ckpt.hlc.physical_ms,
        ckpt.hlc.logical
    )
    .into_bytes()
}

fn sanitize_checkpoint_v2(ckpt: &mut SyncCheckpointV2) {
    ckpt.bookmark_nodes.retain(|id, node| {
        if id.trim().is_empty() || node.id.trim().is_empty() {
            return false;
        }
        if node.parent_id.as_deref() == Some(node.id.as_str()) {
            node.parent_id = None;
        }
        if node.kind == BookmarkNodeKind::Bookmark {
            let Some(ref u) = node.url else {
                return false;
            };
            if !is_safe_synced_url(u, true) {
                return false;
            }
            node.url = Some(u.trim().to_string());
        } else {
            node.url = None;
        }
        node.favicon = sanitize_synced_favicon(&node.favicon);
        true
    });
    ckpt.send_tab_inbox.retain(|id, st| {
        !id.trim().is_empty() && !st.id.trim().is_empty() && is_safe_synced_url(&st.url, true)
    });

    // Collect custom private workspace IDs BEFORE sanitize_snapshot_on_import strips them.
    let private_ws_ids = ckpt
        .snapshot
        .as_ref()
        .map(crate::sync::collect_private_workspace_ids)
        .unwrap_or_default();
    let mut notes: Vec<SyncedNote> = std::mem::take(&mut ckpt.notes).into_values().collect();
    let mut tasks: Vec<SyncedTask> = std::mem::take(&mut ckpt.tasks).into_values().collect();
    let mut exts: Vec<SyncedExtensionManifest> =
        std::mem::take(&mut ckpt.extensions).into_values().collect();
    sanitize_delta_v2_fields_with_private_workspaces(
        &mut notes,
        &mut tasks,
        &mut exts,
        &private_ws_ids,
    );
    ckpt.notes = notes.into_iter().map(|n| (n.id.clone(), n)).collect();
    ckpt.tasks = tasks.into_iter().map(|t| (t.id.clone(), t)).collect();
    ckpt.extensions = exts.into_iter().map(|e| (e.id.clone(), e)).collect();

    if let Some(ref snap) = ckpt.snapshot {
        ckpt.snapshot = Some(sanitize_snapshot_on_import(snap));
    }
}

/// Compresses (`zstd`) and AEAD-seals (`AES-256-GCM`) a [`SyncCheckpointV2`] into an `AEC2` frame.
pub fn seal_checkpoint_v2(
    ckpt: &SyncCheckpointV2,
    enc_key: &[u8; SYNC_KEY_LEN],
) -> Result<Vec<u8>, String> {
    let mut normalized = ckpt.clone();
    normalized.version = BYOC_CHECKPOINT_VERSION;
    if let Some(ref snap) = normalized.snapshot {
        normalized.snapshot = Some(crate::sync::filter_snapshot_by_collections(
            snap,
            &crate::sync::SyncCollectionsConfig {
                bookmarks: true,
                settings: true,
                workspaces: true,
                reading_list: true,
                history: true,
                open_tabs: true,
                vault: true,
            },
        ));
    }
    sanitize_checkpoint_v2(&mut normalized);
    let json = Zeroizing::new(
        serde_json::to_vec(&normalized)
            .map_err(|e| format!("Failed to serialize SyncCheckpointV2: {e}"))?,
    );
    let compressed = Zeroizing::new(
        zstd::encode_all(json.as_slice(), 3)
            .map_err(|e| format!("Failed to zstd-compress SyncCheckpointV2: {e}"))?,
    );

    let aad = build_checkpoint_v2_aad(&normalized);
    let ckpt_key = derive_sync_format_key(enc_key, b"aether-sync:v2:checkpoint-v2-key");
    let cipher = Aes256Gcm::new_from_slice(&*ckpt_key)
        .map_err(|e| format!("Failed to init AES-256-GCM for checkpoint v2: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &compressed,
                aad: &aad,
            },
        )
        .map_err(|e| format!("SyncCheckpointV2 AEAD encryption failed: {e}"))?;

    let aad_len = u32::try_from(aad.len()).map_err(|_| "Checkpoint AAD overflow".to_string())?;
    let mut out = Vec::with_capacity(4 + SYNC_NONCE_LEN + 4 + aad.len() + ciphertext.len());
    out.extend_from_slice(BYOC_CHECKPOINT_MAGIC);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&aad_len.to_le_bytes());
    out.extend_from_slice(&aad);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Verifies AEAD + AAD and decompresses (`zstd`, bounded) an `AEC2` [`SyncCheckpointV2`] frame.
pub fn unseal_checkpoint_v2(
    sealed: &[u8],
    enc_key: &[u8; SYNC_KEY_LEN],
) -> Result<SyncCheckpointV2, String> {
    let min_header = 4 + SYNC_NONCE_LEN + 4;
    if sealed.len() < min_header || &sealed[..4] != BYOC_CHECKPOINT_MAGIC {
        return Err("Invalid SyncCheckpointV2 magic or truncated header".to_string());
    }
    let nonce_bytes = &sealed[4..4 + SYNC_NONCE_LEN];
    let aad_len = u32::from_le_bytes([
        sealed[4 + SYNC_NONCE_LEN],
        sealed[4 + SYNC_NONCE_LEN + 1],
        sealed[4 + SYNC_NONCE_LEN + 2],
        sealed[4 + SYNC_NONCE_LEN + 3],
    ]) as usize;
    if aad_len > 4096 || sealed.len() < min_header + aad_len {
        return Err("Invalid SyncCheckpointV2 AAD length".to_string());
    }
    let aad = &sealed[min_header..min_header + aad_len];
    let ciphertext = &sealed[min_header + aad_len..];

    let ckpt_key = derive_sync_format_key(enc_key, b"aether-sync:v2:checkpoint-v2-key");
    let cipher = Aes256Gcm::new_from_slice(&*ckpt_key)
        .map_err(|e| format!("Failed to init AES-256-GCM for checkpoint v2: {e}"))?;
    let compressed = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(nonce_bytes),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| "SyncCheckpointV2 AEAD authentication failed".to_string())?,
    );

    let decoder = zstd::stream::Decoder::new(compressed.as_slice())
        .map_err(|e| format!("Failed to init zstd decoder for checkpoint v2: {e}"))?;
    let mut decompressed = Zeroizing::new(Vec::new());
    decoder
        .take((MAX_SYNC_BUNDLE_BYTES + 1) as u64)
        .read_to_end(&mut decompressed)
        .map_err(|e| format!("Failed to zstd-decompress SyncCheckpointV2: {e}"))?;
    if decompressed.len() > MAX_SYNC_BUNDLE_BYTES {
        return Err("SyncCheckpointV2 decompressed payload exceeds maximum size".to_string());
    }

    let mut ckpt: SyncCheckpointV2 = serde_json::from_slice(&decompressed)
        .map_err(|e| format!("Failed to deserialize SyncCheckpointV2: {e}"))?;
    if ckpt.version != BYOC_CHECKPOINT_VERSION {
        return Err(format!(
            "Unsupported SyncCheckpointV2 version: {}",
            ckpt.version
        ));
    }
    let expected_aad = build_checkpoint_v2_aad(&ckpt);
    if !constant_time_eq(aad, &expected_aad) {
        return Err("SyncCheckpointV2 AAD metadata mismatch".to_string());
    }
    sanitize_checkpoint_v2(&mut ckpt);
    Ok(ckpt)
}

/// Abstract append-only storage transport for Tier-2 BYOC Sync v2.
pub trait ByocSyncTransport {
    fn list_delta_paths(&self) -> Result<Vec<String>, String>;
    fn put_delta_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String>;
    fn get_delta_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String>;
    fn list_checkpoint_paths(&self) -> Result<Vec<String>, String>;
    fn put_checkpoint_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String>;
    fn get_checkpoint_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String>;
    fn delete_object(&self, rel_path: &str) -> Result<(), String>;
}
