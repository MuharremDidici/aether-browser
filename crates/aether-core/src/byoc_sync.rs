//! Tier-2 `$0/user` BYOC (Bring Your Own Cloud) Sync v2 Transports & Offline CRDT Merge.
//!
//! Provides conflict-free, append-only End-to-End Encrypted Sync v2 over:
//! - [`ByocFsTransport`]: Direct filesystem folder sync into OneDrive, Google Drive Desktop,
//!   iCloud Drive, Dropbox, or local/mounted NAS folders.
//! - [`ByocWebDavTransport`]: WebDAV over `ureq` with strict HTTPS + SSRF IP/hostname guards,
//!   DNS pinning, `redirects(0)`, `MKCOL`, `PROPFIND`, `PUT`, `GET`, and `DELETE`.
//!
//! Canonical object layout inside the sync root:
//! - `AetherSyncV2/deltas/<device_id>/<hlc>-<seq>.delta.enc`
//! - `AetherSyncV2/checkpoints/<hlc>-<device_id>.ckpt.enc`

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::net::is_ssrf_blocked_ip;
use crate::storage::write_bytes_atomic;
use crate::sync::{
    bookmark_tree_has_cycle, constant_time_eq, is_safe_synced_url, merge_bookmark_trees,
    seal_delta_v2, unseal_delta_v2, validate_sync_endpoint_syntax, validate_sync_endpoint_url,
    would_bookmark_move_create_cycle, BookmarkNode, BookmarkNodeKind, HlcTimestamp, SendTabPayload,
    SyncDeltaV2, SyncedExtensionManifest, SyncedNote, SyncedPasskeyEntry, SyncedSpaceRule,
    SyncedTask, SyncedVaultEntry, MAX_SYNC_BUNDLE_BYTES, SYNC_KEY_LEN, SYNC_NONCE_LEN,
};

pub const BYOC_ROOT_DIR: &str = "AetherSyncV2";
pub const BYOC_DELTAS_DIR: &str = "deltas";
pub const BYOC_CHECKPOINTS_DIR: &str = "checkpoints";
pub const BYOC_DELTA_EXT: &str = ".delta.enc";
pub const BYOC_CHECKPOINT_EXT: &str = ".ckpt.enc";
pub const BYOC_CHECKPOINT_MAGIC: &[u8; 4] = b"AEC2";
pub const BYOC_CHECKPOINT_VERSION: u32 = 2;

const WEBDAV_TIMEOUT_SECS: u64 = 15;
const MAX_WEBDAV_XML_BYTES: usize = 4 * 1024 * 1024;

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
fn validate_segment(seg: &str, label: &str) -> Result<String, String> {
    let trimmed = seg.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.len() > 160
        || trimmed.contains(['/', '\\', '\0', ':', '*', '?', '"', '<', '>', '|'])
        || trimmed.chars().any(char::is_control)
    {
        return Err(format!("Invalid {label} segment for BYOC sync"));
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

fn normalize_and_validate_rel_path(rel_path: &str) -> Result<Vec<String>, String> {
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
}

fn build_checkpoint_v2_aad(ckpt: &SyncCheckpointV2) -> Vec<u8> {
    format!(
        "aether-sync:checkpoint-v2:{}:{}:{}:{}",
        ckpt.namespace_id, ckpt.created_by_device_id, ckpt.hlc.physical_ms, ckpt.hlc.logical
    )
    .into_bytes()
}

/// Compresses (`zstd`) and AEAD-seals (`AES-256-GCM`) a [`SyncCheckpointV2`] into an `AEC2` frame.
pub fn seal_checkpoint_v2(
    ckpt: &SyncCheckpointV2,
    enc_key: &[u8; SYNC_KEY_LEN],
) -> Result<Vec<u8>, String> {
    let mut normalized = ckpt.clone();
    normalized.version = BYOC_CHECKPOINT_VERSION;
    let json = Zeroizing::new(
        serde_json::to_vec(&normalized)
            .map_err(|e| format!("Failed to serialize SyncCheckpointV2: {e}"))?,
    );
    let compressed = Zeroizing::new(
        zstd::encode_all(json.as_slice(), 3)
            .map_err(|e| format!("Failed to zstd-compress SyncCheckpointV2: {e}"))?,
    );

    let aad = build_checkpoint_v2_aad(&normalized);
    let cipher = Aes256Gcm::new_from_slice(enc_key)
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

    let cipher = Aes256Gcm::new_from_slice(enc_key)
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

    let ckpt: SyncCheckpointV2 = serde_json::from_slice(&decompressed)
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

/// Direct folder-backed BYOC transport for OneDrive, Google Drive Desktop, iCloud Drive, Dropbox, or NAS.
#[derive(Debug, Clone)]
pub struct ByocFsTransport {
    root_dir: PathBuf,
}

impl ByocFsTransport {
    /// Creates a folder-backed transport rooted at `root_dir` (creating `AetherSyncV2/` subdirectories on demand).
    pub fn new(root_dir: impl Into<PathBuf>) -> Result<Self, String> {
        let root_dir = root_dir.into();
        if root_dir.as_os_str().is_empty() {
            return Err("BYOC folder root cannot be empty".to_string());
        }
        for comp in root_dir.components() {
            if matches!(comp, Component::ParentDir) {
                return Err("BYOC folder root must not contain parent '..' segments".to_string());
            }
        }
        Ok(Self { root_dir })
    }

    /// Creates a transport using the default desktop sync folder for a known provider.
    pub fn for_provider(provider: ByocFolderProvider) -> Result<Self, String> {
        let hint = provider.default_folder_hint().ok_or_else(|| {
            "No automatic path hint for NasOrCustom; supply explicit path".to_string()
        })?;
        Self::new(hint)
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    fn resolve_validated(&self, rel_path: &str) -> Result<PathBuf, String> {
        let parts = normalize_and_validate_rel_path(rel_path)?;
        let mut full = self.root_dir.clone();
        for p in parts {
            full.push(p);
        }
        Ok(full)
    }

    fn read_bounded_file(path: &Path) -> Result<Vec<u8>, String> {
        let meta = fs::metadata(path).map_err(|e| format!("Failed to stat BYOC object: {e}"))?;
        if meta.len() > MAX_SYNC_BUNDLE_BYTES as u64 {
            return Err("BYOC object exceeds maximum allowed bundle size".to_string());
        }
        let file = fs::File::open(path).map_err(|e| format!("Failed to open BYOC object: {e}"))?;
        let mut bytes = Vec::new();
        file.take((MAX_SYNC_BUNDLE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Failed to read BYOC object: {e}"))?;
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("BYOC object exceeds maximum allowed bundle size".to_string());
        }
        Ok(bytes)
    }
}

impl ByocSyncTransport for ByocFsTransport {
    fn list_delta_paths(&self) -> Result<Vec<String>, String> {
        let deltas_root = self.root_dir.join(BYOC_ROOT_DIR).join(BYOC_DELTAS_DIR);
        if !deltas_root.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let dev_entries = fs::read_dir(&deltas_root)
            .map_err(|e| format!("Failed to read BYOC deltas directory: {e}"))?;
        for dev_res in dev_entries {
            let dev_entry = dev_res.map_err(|e| format!("Failed to list device dir: {e}"))?;
            let dev_type = dev_entry
                .file_type()
                .map_err(|e| format!("Failed to inspect device dir type: {e}"))?;
            if !dev_type.is_dir() {
                continue;
            }
            let dev_name = dev_entry.file_name().to_string_lossy().into_owned();
            if validate_segment(&dev_name, "device_id").is_err() {
                continue;
            }
            let file_entries = fs::read_dir(dev_entry.path())
                .map_err(|e| format!("Failed to read device delta dir: {e}"))?;
            for file_res in file_entries {
                let file_entry = file_res.map_err(|e| format!("Failed to list delta file: {e}"))?;
                let file_type = file_entry
                    .file_type()
                    .map_err(|e| format!("Failed to inspect delta file type: {e}"))?;
                if !file_type.is_file() {
                    continue;
                }
                let fname = file_entry.file_name().to_string_lossy().into_owned();
                if fname.starts_with('.') || !fname.ends_with(BYOC_DELTA_EXT) {
                    continue;
                }
                if validate_segment(&fname, "delta_file").is_ok() {
                    out.push(format!(
                        "{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}/{dev_name}/{fname}"
                    ));
                }
            }
        }
        out.sort();
        Ok(out)
    }

    fn put_delta_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("Delta payload exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let target = self.resolve_validated(rel_path)?;
        if target.exists() {
            return Err(format!("Append-only delta already exists: {rel_path}"));
        }
        write_bytes_atomic(&target, bytes)
            .map_err(|e| format!("Failed to write BYOC delta atomically: {e}"))
    }

    fn get_delta_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let target = self.resolve_validated(rel_path)?;
        Self::read_bounded_file(&target)
    }

    fn list_checkpoint_paths(&self) -> Result<Vec<String>, String> {
        let ckpt_root = self.root_dir.join(BYOC_ROOT_DIR).join(BYOC_CHECKPOINTS_DIR);
        if !ckpt_root.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let entries = fs::read_dir(&ckpt_root)
            .map_err(|e| format!("Failed to read BYOC checkpoints directory: {e}"))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| format!("Failed to list checkpoint file: {e}"))?;
            let ftype = entry
                .file_type()
                .map_err(|e| format!("Failed to inspect checkpoint file type: {e}"))?;
            if !ftype.is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().into_owned();
            if fname.starts_with('.') || !fname.ends_with(BYOC_CHECKPOINT_EXT) {
                continue;
            }
            if validate_segment(&fname, "checkpoint_file").is_ok() {
                out.push(format!("{BYOC_ROOT_DIR}/{BYOC_CHECKPOINTS_DIR}/{fname}"));
            }
        }
        out.sort();
        Ok(out)
    }

    fn put_checkpoint_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("Checkpoint payload exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let target = self.resolve_validated(rel_path)?;
        write_bytes_atomic(&target, bytes)
            .map_err(|e| format!("Failed to write BYOC checkpoint atomically: {e}"))
    }

    fn get_checkpoint_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let target = self.resolve_validated(rel_path)?;
        Self::read_bounded_file(&target)
    }

    fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        let target = self.resolve_validated(rel_path)?;
        match fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("Failed to delete BYOC object: {err}")),
        }
    }
}

/// Authentication method for [`ByocWebDavTransport`].
#[derive(Debug, Clone)]
pub enum ByocWebDavAuth {
    None,
    Basic { username: String, password: String },
    Bearer(String),
}

impl ByocWebDavAuth {
    fn header_value(&self) -> Option<String> {
        use base64::engine::general_purpose::STANDARD as B64;
        use base64::Engine;
        match self {
            Self::None => None,
            Self::Basic { username, password } => {
                let raw = Zeroizing::new(format!("{username}:{password}"));
                Some(format!("Basic {}", B64.encode(raw.as_bytes())))
            }
            Self::Bearer(tok) => {
                let trimmed = tok.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(format!("Bearer {trimmed}"))
                }
            }
        }
    }
}

struct PinnedWebDavResolver {
    expected_netloc: String,
    pinned_addrs: Vec<SocketAddr>,
}

impl ureq::Resolver for PinnedWebDavResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        if !netloc.eq_ignore_ascii_case(&self.expected_netloc) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Unexpected redirect or netloc mismatch in pinned WebDAV resolver",
            ));
        }
        Ok(self.pinned_addrs.clone())
    }
}

/// WebDAV BYOC Sync v2 transport over `ureq` with strict HTTPS + SSRF URL validation,
/// DNS pinning, and `redirects(0)`.
pub struct ByocWebDavTransport {
    base_url: String,
    agent: ureq::Agent,
    auth: ByocWebDavAuth,
    no_lan_header: bool,
}

impl ByocWebDavTransport {
    /// Constructs a WebDAV transport after validating `raw_url` against SSRF rules.
    /// When `proxy_url` is supplied, OS DNS resolution is skipped so resolution happens inside the proxy.
    pub fn new(
        raw_url: &str,
        auth: ByocWebDavAuth,
        proxy_url: Option<&str>,
    ) -> Result<Self, String> {
        let active_proxy = proxy_url.map(str::trim).filter(|s| !s.is_empty());
        let mut builder = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(WEBDAV_TIMEOUT_SECS))
            .timeout_write(Duration::from_secs(10))
            .timeout(Duration::from_secs(WEBDAV_TIMEOUT_SECS));

        let base_url = if let Some(raw_proxy) = active_proxy {
            let (_, normalized, _) = validate_sync_endpoint_syntax(raw_url)?;
            let proxy = ureq::Proxy::new(raw_proxy)
                .map_err(|e| format!("Invalid WebDAV proxy URL: {e}"))?;
            builder = builder.proxy(proxy);
            normalized
        } else {
            let validated = validate_sync_endpoint_url(raw_url)?;
            // Extra defense: double-check every resolved IP with is_ssrf_blocked_ip
            for sock in &validated.pinned_addrs {
                if is_ssrf_blocked_ip(sock.ip()) {
                    return Err(format!(
                        "WebDAV endpoint resolved to blocked IP {} (SSRF guard)",
                        sock.ip()
                    ));
                }
            }
            let expected_netloc = if validated.host.contains(':') {
                format!("[{}]:{}", validated.host, validated.port)
            } else {
                format!("{}:{}", validated.host, validated.port)
            };
            builder = builder.resolver(PinnedWebDavResolver {
                expected_netloc,
                pinned_addrs: validated.pinned_addrs,
            });
            validated.base_url
        };

        Ok(Self {
            base_url,
            agent: builder.build(),
            auth,
            no_lan_header: active_proxy.is_some(),
        })
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(base_url: impl Into<String>, auth: ByocWebDavAuth) -> Self {
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(5))
            .build();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            agent,
            auth,
            no_lan_header: false,
        }
    }

    /// Validates that a WebDAV base URL complies with SSRF and HTTPS rules without dialing.
    pub fn validate_url_syntax(raw_url: &str) -> Result<String, String> {
        let (_, normalized, _) = validate_sync_endpoint_syntax(raw_url)?;
        Ok(normalized)
    }

    /// Validates DNS resolution of a WebDAV URL against SSRF rules.
    pub fn validate_url_and_dns(raw_url: &str) -> Result<Vec<SocketAddr>, String> {
        let (parsed, _, port) = validate_sync_endpoint_syntax(raw_url)?;
        let host = parsed
            .host_str()
            .ok_or_else(|| "WebDAV URL missing host".to_string())?
            .trim_matches(['[', ']']);
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("Failed to resolve WebDAV DNS: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err("WebDAV DNS resolved to zero addresses".to_string());
        }
        for addr in &addrs {
            if is_ssrf_blocked_ip(addr.ip()) {
                return Err(format!(
                    "WebDAV endpoint resolved to blocked IP {} (SSRF guard)",
                    addr.ip()
                ));
            }
        }
        Ok(addrs)
    }

    fn apply_headers(&self, mut req: ureq::Request) -> ureq::Request {
        if self.no_lan_header {
            req = req.set("X-Aether-No-Lan", "1");
        }
        if let Some(auth_val) = self.auth.header_value() {
            req = req.set("Authorization", &auth_val);
        }
        req
    }

    fn object_url(&self, rel_path: &str) -> String {
        format!(
            "{}/{}",
            self.base_url.trim_end_matches('/'),
            rel_path.trim_start_matches('/')
        )
    }

    fn ensure_collection(&self, rel_dir: &str) -> Result<(), String> {
        let url = format!("{}/", self.object_url(rel_dir).trim_end_matches('/'));
        let req = self.apply_headers(self.agent.request("MKCOL", &url));
        match req.call() {
            Ok(resp) => {
                let code = resp.status();
                if code < 300 || code == 405 {
                    Ok(())
                } else {
                    Err(format!("WebDAV MKCOL {url} failed with HTTP {code}"))
                }
            }
            // 405 Method Not Allowed / 301 Moved Permanently are standard WebDAV responses when collection exists
            Err(ureq::Error::Status(405 | 301, _)) => Ok(()),
            Err(ureq::Error::Status(code, _)) => {
                Err(format!("WebDAV MKCOL {url} failed with HTTP {code}"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("WebDAV MKCOL {url} transport error: {t}"))
            }
        }
    }

    fn ensure_parent_collections(&self, parts: &[String]) -> Result<(), String> {
        let mut accum = String::new();
        for dir in &parts[..parts.len() - 1] {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(dir);
            self.ensure_collection(&accum)?;
        }
        Ok(())
    }

    fn propfind_hrefs(&self, rel_dir: &str) -> Result<Vec<String>, String> {
        let url = format!("{}/", self.object_url(rel_dir).trim_end_matches('/'));
        let propfind_body = br#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/></D:prop></D:propfind>"#;
        let req = self
            .apply_headers(self.agent.request("PROPFIND", &url))
            .set("Depth", "1")
            .set("Content-Type", "application/xml; charset=utf-8");

        let resp = match req.send_bytes(propfind_body) {
            Ok(r) => r,
            Err(ureq::Error::Status(404, _)) => return Ok(Vec::new()),
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("WebDAV PROPFIND {url} failed with HTTP {code}"));
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(format!("WebDAV PROPFIND {url} transport error: {t}"));
            }
        };
        if resp.status() >= 300 {
            return Err(format!(
                "WebDAV PROPFIND {url} returned unexpected HTTP {}",
                resp.status()
            ));
        }
        let mut xml = Vec::new();
        resp.into_reader()
            .take((MAX_WEBDAV_XML_BYTES + 1) as u64)
            .read_to_end(&mut xml)
            .map_err(|e| format!("Failed to read WebDAV PROPFIND XML: {e}"))?;
        if xml.len() > MAX_WEBDAV_XML_BYTES {
            return Err("WebDAV PROPFIND XML exceeded size limit".to_string());
        }
        let text = String::from_utf8_lossy(&xml);
        Ok(extract_webdav_hrefs(&text))
    }

    fn get_object_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let url = self.object_url(rel_path);
        let req = self.apply_headers(self.agent.get(&url));
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("WebDAV GET {url} failed with HTTP {code}"));
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(format!("WebDAV GET {url} transport error: {t}"));
            }
        };
        if resp.status() >= 300 {
            return Err(format!(
                "WebDAV GET {url} returned unexpected HTTP {}",
                resp.status()
            ));
        }
        let mut bytes = Vec::new();
        resp.into_reader()
            .take((MAX_SYNC_BUNDLE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Failed to read WebDAV object body: {e}"))?;
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("WebDAV object exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        Ok(bytes)
    }

    fn put_object_bytes(
        &self,
        rel_path: &str,
        bytes: &[u8],
        if_none_match_star: bool,
    ) -> Result<(), String> {
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("WebDAV payload exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let parts = normalize_and_validate_rel_path(rel_path)?;
        self.ensure_parent_collections(&parts)?;
        let url = self.object_url(rel_path);
        let mut req = self
            .apply_headers(self.agent.put(&url))
            .set("Content-Type", "application/octet-stream");
        if if_none_match_star {
            req = req.set("If-None-Match", "*");
        }
        match req.send_bytes(bytes) {
            Ok(resp) => {
                if resp.status() >= 300 {
                    Err(format!(
                        "WebDAV PUT {url} returned unexpected HTTP {}",
                        resp.status()
                    ))
                } else {
                    Ok(())
                }
            }
            Err(ureq::Error::Status(code, _)) => {
                Err(format!("WebDAV PUT {url} failed with HTTP {code}"))
            }
            Err(ureq::Error::Transport(t)) => Err(format!("WebDAV PUT {url} transport error: {t}")),
        }
    }
}

impl ByocSyncTransport for ByocWebDavTransport {
    fn list_delta_paths(&self) -> Result<Vec<String>, String> {
        let top_hrefs = self.propfind_hrefs(&format!("{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}"))?;
        let mut device_dirs = BTreeSet::new();
        for href in top_hrefs {
            if let Some(dev) =
                extract_subsegment_after(&href, &format!("{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}/"))
            {
                if validate_segment(&dev, "device_id").is_ok() {
                    device_dirs.insert(dev);
                }
            }
        }
        let mut deltas = Vec::new();
        for dev in device_dirs {
            let dir_rel = format!("{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}/{dev}");
            let child_hrefs = self.propfind_hrefs(&dir_rel)?;
            for href in child_hrefs {
                if let Some(fname) = extract_subsegment_after(&href, &format!("{dir_rel}/")) {
                    if !fname.starts_with('.')
                        && fname.ends_with(BYOC_DELTA_EXT)
                        && validate_segment(&fname, "delta_file").is_ok()
                    {
                        deltas.push(format!("{dir_rel}/{fname}"));
                    }
                }
            }
        }
        deltas.sort();
        deltas.dedup();
        Ok(deltas)
    }

    fn put_delta_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        self.put_object_bytes(rel_path, bytes, true)
    }

    fn get_delta_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        normalize_and_validate_rel_path(rel_path)?;
        self.get_object_bytes(rel_path)
    }

    fn list_checkpoint_paths(&self) -> Result<Vec<String>, String> {
        let ckpt_dir = format!("{BYOC_ROOT_DIR}/{BYOC_CHECKPOINTS_DIR}");
        let hrefs = self.propfind_hrefs(&ckpt_dir)?;
        let mut out = Vec::new();
        for href in hrefs {
            if let Some(fname) = extract_subsegment_after(&href, &format!("{ckpt_dir}/")) {
                if !fname.starts_with('.')
                    && fname.ends_with(BYOC_CHECKPOINT_EXT)
                    && validate_segment(&fname, "checkpoint_file").is_ok()
                {
                    out.push(format!("{ckpt_dir}/{fname}"));
                }
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    fn put_checkpoint_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        self.put_object_bytes(rel_path, bytes, false)
    }

    fn get_checkpoint_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        normalize_and_validate_rel_path(rel_path)?;
        self.get_object_bytes(rel_path)
    }

    fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        normalize_and_validate_rel_path(rel_path)?;
        let url = self.object_url(rel_path);
        let req = self.apply_headers(self.agent.delete(&url));
        match req.call() {
            Ok(resp) => {
                if resp.status() >= 300 {
                    Err(format!(
                        "WebDAV DELETE {url} returned HTTP {}",
                        resp.status()
                    ))
                } else {
                    Ok(())
                }
            }
            Err(ureq::Error::Status(404, _)) => Ok(()),
            Err(ureq::Error::Status(code, _)) => {
                Err(format!("WebDAV DELETE {url} failed with HTTP {code}"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("WebDAV DELETE {url} transport error: {t}"))
            }
        }
    }
}

fn extract_webdav_hrefs(xml: &str) -> Vec<String> {
    let mut hrefs = Vec::new();
    let lower = xml.to_ascii_lowercase();
    let mut cursor = 0usize;
    while let Some(open_rel) = lower[cursor..].find("href>") {
        let tag_end = cursor + open_rel + "href>".len();
        // Verify this is an opening tag (<href> or <d:href> etc.), not </href>
        let prefix_start = lower[cursor..cursor + open_rel]
            .rfind('<')
            .map(|i| cursor + i);
        let is_closing = prefix_start.is_some_and(|s| lower[s..].starts_with("</"));
        if is_closing {
            cursor = tag_end;
            continue;
        }
        if let Some(close_rel) = lower[tag_end..].find("</") {
            let raw = xml[tag_end..tag_end + close_rel].trim();
            if !raw.is_empty() {
                hrefs.push(raw.to_string());
            }
            cursor = tag_end + close_rel + 2;
        } else {
            break;
        }
    }
    hrefs
}

fn extract_subsegment_after(href: &str, marker: &str) -> Option<String> {
    let path_only = if let Ok(parsed) = url::Url::parse(href) {
        parsed.path().to_string()
    } else {
        href.to_string()
    };
    let idx = path_only.find(marker)?;
    let rest = path_only[idx + marker.len()..].trim_end_matches('/');
    if rest.is_empty() || rest.contains('/') {
        return None;
    }
    Some(rest.to_string())
}

/// Canonical HLC-ordered LWW CRDT merge helper for Sync v2 entities.
fn lww_hlc_tie_hash<T: Serialize>(val: &T) -> [u8; 32] {
    let bytes = serde_json::to_vec(val).unwrap_or_default();
    Sha256::digest(&bytes).into()
}

fn merge_hlc_lww<T: Clone + Serialize>(
    local: &T,
    l_ts: &HlcTimestamp,
    l_del: bool,
    remote: &T,
    r_ts: &HlcTimestamp,
    r_del: bool,
) -> T {
    if l_ts != r_ts {
        return if l_ts > r_ts {
            local.clone()
        } else {
            remote.clone()
        };
    }
    if (l_del, lww_hlc_tie_hash(local)) >= (r_del, lww_hlc_tie_hash(remote)) {
        local.clone()
    } else {
        remote.clone()
    }
}

/// Local replica state for Tier-2 BYOC Sync v2 with offline edit tracking & CRDT convergence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncV2ReplicaState {
    pub namespace_id: String,
    pub device_id: String,
    pub hlc: HlcTimestamp,
    pub local_seq: u64,
    pub applied_delta_paths: BTreeSet<String>,
    pub bookmark_nodes: BTreeMap<String, BookmarkNode>,
    pub vault_entries: BTreeMap<String, SyncedVaultEntry>,
    pub passkeys: BTreeMap<String, SyncedPasskeyEntry>,
    pub notes: BTreeMap<String, SyncedNote>,
    pub tasks: BTreeMap<String, SyncedTask>,
    pub space_rules: BTreeMap<String, SyncedSpaceRule>,
    pub extensions: BTreeMap<String, SyncedExtensionManifest>,
    pub send_tab_inbox: BTreeMap<String, SendTabPayload>,
    #[serde(default)]
    bookmark_moves: BTreeMap<String, Vec<BookmarkMoveEntry>>,
    #[serde(default)]
    pending: SyncDeltaV2,
    #[serde(default)]
    has_pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BookmarkMoveEntry {
    move_ts: HlcTimestamp,
    parent_id: Option<String>,
    fractional_index: String,
}

impl SyncV2ReplicaState {
    /// Initializes a new Sync v2 replica state for `(namespace_id, device_id)`.
    pub fn new(
        namespace_id: impl Into<String>,
        device_id: impl Into<String>,
    ) -> Result<Self, String> {
        let ns = validate_segment(&namespace_id.into(), "namespace_id")?;
        let dev = validate_segment(&device_id.into(), "device_id")?;
        Ok(Self {
            namespace_id: ns.clone(),
            device_id: dev.clone(),
            hlc: HlcTimestamp::new(0, 0, dev.clone()),
            local_seq: 0,
            applied_delta_paths: BTreeSet::new(),
            bookmark_nodes: BTreeMap::new(),
            vault_entries: BTreeMap::new(),
            passkeys: BTreeMap::new(),
            notes: BTreeMap::new(),
            tasks: BTreeMap::new(),
            space_rules: BTreeMap::new(),
            extensions: BTreeMap::new(),
            send_tab_inbox: BTreeMap::new(),
            bookmark_moves: BTreeMap::new(),
            pending: SyncDeltaV2 {
                version: crate::sync::SYNC_DELTA_V2_VERSION,
                namespace_id: ns,
                device_id: dev.clone(),
                seq: 0,
                hlc: HlcTimestamp::new(0, 0, dev),
                ..Default::default()
            },
            has_pending: false,
        })
    }

    pub fn has_pending_changes(&self) -> bool {
        self.has_pending
    }

    fn record_bookmark_moves_and_merge(&mut self, incoming: &BTreeMap<String, BookmarkNode>) {
        for (id, node) in incoming {
            if node.id.trim().is_empty() {
                continue;
            }
            if node.kind == BookmarkNodeKind::Bookmark
                && node
                    .url
                    .as_deref()
                    .is_none_or(|u| !is_safe_synced_url(u, true))
            {
                continue;
            }
            let entry = BookmarkMoveEntry {
                move_ts: node.move_ts.clone(),
                parent_id: node.parent_id.clone(),
                fractional_index: node.fractional_index.clone(),
            };
            let list = self.bookmark_moves.entry(id.clone()).or_default();
            if !list.iter().any(|m| m.move_ts == entry.move_ts) {
                list.push(entry);
                list.sort_by(|a, b| a.move_ts.cmp(&b.move_ts));
                if list.len() > 32 {
                    let excess = list.len() - 32;
                    list.drain(0..excess);
                }
            }
        }

        let mut merged = merge_bookmark_trees(&self.bookmark_nodes, incoming);
        for node in merged.values_mut() {
            node.parent_id = None;
        }

        let mut all_moves: Vec<(&str, &BookmarkMoveEntry)> = Vec::new();
        for (id, entries) in &self.bookmark_moves {
            if merged.contains_key(id) {
                for e in entries {
                    all_moves.push((id.as_str(), e));
                }
            }
        }
        all_moves.sort_by(|a, b| {
            a.1.move_ts
                .cmp(&b.1.move_ts)
                .then_with(|| a.0.cmp(b.0))
                .then_with(|| a.1.parent_id.cmp(&b.1.parent_id))
                .then_with(|| a.1.fractional_index.cmp(&b.1.fractional_index))
        });

        for (id, mv) in all_moves {
            let valid_parent = mv
                .parent_id
                .as_deref()
                .filter(|pid| merged.contains_key(*pid));
            if !would_bookmark_move_create_cycle(&merged, id, valid_parent) {
                if let Some(node) = merged.get_mut(id) {
                    node.parent_id = valid_parent.map(str::to_string);
                    node.fractional_index = mv.fractional_index.clone();
                    node.move_ts = mv.move_ts.clone();
                }
            }
        }
        self.bookmark_nodes = merged;
    }

    /// Upserts or moves a bookmark/folder node locally and stages it for the next outbound delta.
    pub fn upsert_bookmark_node(&mut self, mut node: BookmarkNode, now_ms: u64) -> BookmarkNode {
        let ts = self.hlc.tick(now_ms);
        node.updated_at = ts.clone();
        node.move_ts = ts;
        let single = BTreeMap::from([(node.id.clone(), node.clone())]);
        self.record_bookmark_moves_and_merge(&single);
        self.pending.bookmark_nodes.push(node.clone());
        self.has_pending = true;
        node
    }

    /// Upserts a per-entry encrypted vault record locally.
    pub fn upsert_vault_entry(
        &mut self,
        mut entry: SyncedVaultEntry,
        now_ms: u64,
    ) -> SyncedVaultEntry {
        entry.updated_at = self.hlc.tick(now_ms);
        self.vault_entries.insert(entry.id.clone(), entry.clone());
        self.pending.vault_entries.push(entry.clone());
        self.has_pending = true;
        entry
    }

    /// Upserts a Passkey record locally, enforcing monotonic `sign_count`.
    pub fn upsert_passkey(
        &mut self,
        mut passkey: SyncedPasskeyEntry,
        now_ms: u64,
    ) -> SyncedPasskeyEntry {
        passkey.updated_at = self.hlc.tick(now_ms);
        let merged = match self.passkeys.get(&passkey.credential_id) {
            Some(prev) => prev.merge(&passkey),
            None => passkey,
        };
        self.passkeys
            .insert(merged.credential_id.clone(), merged.clone());
        self.pending.passkeys.push(merged.clone());
        self.has_pending = true;
        merged
    }

    /// Upserts a synced workspace note locally.
    pub fn upsert_note(&mut self, mut note: SyncedNote, now_ms: u64) -> SyncedNote {
        note.updated_at = self.hlc.tick(now_ms);
        self.notes.insert(note.id.clone(), note.clone());
        self.pending.notes.push(note.clone());
        self.has_pending = true;
        note
    }

    /// Upserts a synced task locally.
    pub fn upsert_task(&mut self, mut task: SyncedTask, now_ms: u64) -> SyncedTask {
        task.updated_at = self.hlc.tick(now_ms);
        self.tasks.insert(task.id.clone(), task.clone());
        self.pending.tasks.push(task.clone());
        self.has_pending = true;
        task
    }

    /// Upserts a Space Router rule locally.
    pub fn upsert_space_rule(&mut self, mut rule: SyncedSpaceRule, now_ms: u64) -> SyncedSpaceRule {
        rule.updated_at = self.hlc.tick(now_ms);
        self.space_rules.insert(rule.rule.id.clone(), rule.clone());
        self.pending.space_rules.push(rule.clone());
        self.has_pending = true;
        rule
    }

    /// Upserts an extension manifest locally.
    pub fn upsert_extension(
        &mut self,
        mut ext: SyncedExtensionManifest,
        now_ms: u64,
    ) -> SyncedExtensionManifest {
        ext.updated_at = self.hlc.tick(now_ms);
        self.extensions.insert(ext.id.clone(), ext.clone());
        self.pending.extensions.push(ext.clone());
        self.has_pending = true;
        ext
    }

    /// Stages a Send-Tab item for delivery in the next delta.
    pub fn queue_send_tab(&mut self, mut item: SendTabPayload, now_ms: u64) -> Result<(), String> {
        if item.id.trim().is_empty() || !is_safe_synced_url(&item.url, true) {
            return Err("Invalid Send-Tab item URL or empty id".to_string());
        }
        item.sender_device_id = self.device_id.clone();
        if item.sent_at_ms == 0 {
            item.sent_at_ms = now_ms;
        }
        self.send_tab_inbox.insert(item.id.clone(), item.clone());
        self.pending.send_tabs.push(item);
        self.has_pending = true;
        Ok(())
    }

    /// Takes any staged outbound changes into a finalized [`SyncDeltaV2`].
    pub fn take_pending_delta(&mut self, now_ms: u64) -> Option<SyncDeltaV2> {
        if !self.has_pending {
            return None;
        }
        self.local_seq = self.local_seq.saturating_add(1);
        let ts = self.hlc.tick(now_ms);
        let mut delta = std::mem::take(&mut self.pending);
        delta.version = crate::sync::SYNC_DELTA_V2_VERSION;
        delta.namespace_id = self.namespace_id.clone();
        delta.device_id = self.device_id.clone();
        delta.seq = self.local_seq;
        delta.hlc = ts.clone();
        self.pending = SyncDeltaV2 {
            version: crate::sync::SYNC_DELTA_V2_VERSION,
            namespace_id: self.namespace_id.clone(),
            device_id: self.device_id.clone(),
            seq: 0,
            hlc: ts,
            ..Default::default()
        };
        self.has_pending = false;
        Some(delta)
    }

    /// Applies an unsealed remote [`SyncDeltaV2`] deterministically into local CRDT state.
    pub fn apply_delta(&mut self, delta: &SyncDeltaV2, now_ms: u64) -> Result<(), String> {
        if delta.namespace_id != self.namespace_id {
            return Err(format!(
                "Delta namespace mismatch: expected {}, got {}",
                self.namespace_id, delta.namespace_id
            ));
        }
        self.hlc.receive(&delta.hlc, now_ms);

        if !delta.bookmark_nodes.is_empty() {
            let mut incoming = BTreeMap::new();
            for node in &delta.bookmark_nodes {
                incoming.insert(node.id.clone(), node.clone());
            }
            self.record_bookmark_moves_and_merge(&incoming);
        }

        for entry in &delta.vault_entries {
            let merged = match self.vault_entries.get(&entry.id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    entry,
                    &entry.updated_at,
                    entry.deleted,
                ),
                None => entry.clone(),
            };
            self.vault_entries.insert(entry.id.clone(), merged);
        }

        for pk in &delta.passkeys {
            let merged = match self.passkeys.get(&pk.credential_id) {
                Some(prev) => prev.merge(pk),
                None => pk.clone(),
            };
            self.passkeys.insert(pk.credential_id.clone(), merged);
        }

        for note in &delta.notes {
            let merged = match self.notes.get(&note.id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    note,
                    &note.updated_at,
                    note.deleted,
                ),
                None => note.clone(),
            };
            self.notes.insert(note.id.clone(), merged);
        }

        for task in &delta.tasks {
            let merged = match self.tasks.get(&task.id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    task,
                    &task.updated_at,
                    task.deleted,
                ),
                None => task.clone(),
            };
            self.tasks.insert(task.id.clone(), merged);
        }

        for sr in &delta.space_rules {
            let merged = match self.space_rules.get(&sr.rule.id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    sr,
                    &sr.updated_at,
                    sr.deleted,
                ),
                None => sr.clone(),
            };
            self.space_rules.insert(sr.rule.id.clone(), merged);
        }

        for ext in &delta.extensions {
            let merged = match self.extensions.get(&ext.id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    ext,
                    &ext.updated_at,
                    ext.deleted,
                ),
                None => ext.clone(),
            };
            self.extensions.insert(ext.id.clone(), merged);
        }

        for st in &delta.send_tabs {
            if !st.id.trim().is_empty() && is_safe_synced_url(&st.url, true) {
                self.send_tab_inbox
                    .entry(st.id.clone())
                    .and_modify(|existing| {
                        if st.sent_at_ms > existing.sent_at_ms {
                            *existing = st.clone();
                        }
                    })
                    .or_insert_with(|| st.clone());
            }
        }

        Ok(())
    }

    /// Exports a full compacted [`SyncCheckpointV2`] snapshot of the current state.
    pub fn to_checkpoint(&self) -> SyncCheckpointV2 {
        SyncCheckpointV2 {
            version: BYOC_CHECKPOINT_VERSION,
            namespace_id: self.namespace_id.clone(),
            created_by_device_id: self.device_id.clone(),
            hlc: self.hlc.clone(),
            compacted_deltas: self.applied_delta_paths.clone(),
            bookmark_nodes: self.bookmark_nodes.clone(),
            vault_entries: self.vault_entries.clone(),
            passkeys: self.passkeys.clone(),
            notes: self.notes.clone(),
            tasks: self.tasks.clone(),
            space_rules: self.space_rules.clone(),
            extensions: self.extensions.clone(),
            send_tab_inbox: self.send_tab_inbox.clone(),
        }
    }

    /// Merges a [`SyncCheckpointV2`] into local state (e.g. cold-start catch-up).
    pub fn apply_checkpoint(&mut self, ckpt: &SyncCheckpointV2, now_ms: u64) -> Result<(), String> {
        if ckpt.namespace_id != self.namespace_id {
            return Err("Checkpoint namespace mismatch".to_string());
        }
        self.hlc.receive(&ckpt.hlc, now_ms);
        self.applied_delta_paths
            .extend(ckpt.compacted_deltas.iter().cloned());
        if !ckpt.bookmark_nodes.is_empty() {
            self.record_bookmark_moves_and_merge(&ckpt.bookmark_nodes);
        }
        for (id, entry) in &ckpt.vault_entries {
            let merged = match self.vault_entries.get(id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    entry,
                    &entry.updated_at,
                    entry.deleted,
                ),
                None => entry.clone(),
            };
            self.vault_entries.insert(id.clone(), merged);
        }
        for (id, pk) in &ckpt.passkeys {
            let merged = match self.passkeys.get(id) {
                Some(prev) => prev.merge(pk),
                None => pk.clone(),
            };
            self.passkeys.insert(id.clone(), merged);
        }
        for (id, note) in &ckpt.notes {
            let merged = match self.notes.get(id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    note,
                    &note.updated_at,
                    note.deleted,
                ),
                None => note.clone(),
            };
            self.notes.insert(id.clone(), merged);
        }
        for (id, task) in &ckpt.tasks {
            let merged = match self.tasks.get(id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    task,
                    &task.updated_at,
                    task.deleted,
                ),
                None => task.clone(),
            };
            self.tasks.insert(id.clone(), merged);
        }
        for (id, sr) in &ckpt.space_rules {
            let merged = match self.space_rules.get(id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    sr,
                    &sr.updated_at,
                    sr.deleted,
                ),
                None => sr.clone(),
            };
            self.space_rules.insert(id.clone(), merged);
        }
        for (id, ext) in &ckpt.extensions {
            let merged = match self.extensions.get(id) {
                Some(prev) => merge_hlc_lww(
                    prev,
                    &prev.updated_at,
                    prev.deleted,
                    ext,
                    &ext.updated_at,
                    ext.deleted,
                ),
                None => ext.clone(),
            };
            self.extensions.insert(id.clone(), merged);
        }
        for (id, st) in &ckpt.send_tab_inbox {
            if !st.id.trim().is_empty() && is_safe_synced_url(&st.url, true) {
                self.send_tab_inbox
                    .entry(id.clone())
                    .and_modify(|existing| {
                        if st.sent_at_ms > existing.sent_at_ms {
                            *existing = st.clone();
                        }
                    })
                    .or_insert_with(|| st.clone());
            }
        }
        debug_assert!(!bookmark_tree_has_cycle(&self.bookmark_nodes));
        Ok(())
    }
}

/// Summary returned after a [`sync_byoc_roundtrip`] execution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ByocSyncReport {
    pub checkpoint_applied: Option<String>,
    pub deltas_pulled: usize,
    pub delta_pushed: Option<String>,
}

/// Executes a full conflict-free BYOC Sync v2 roundtrip:
/// 1. Pulls & merges the latest checkpoint (if present),
/// 2. Pulls, decrypts (`unseal_delta_v2`), and CRDT-merges any unseen `.delta.enc` files,
/// 3. Seals (`seal_delta_v2`) and appends any pending local changes to `AetherSyncV2/deltas/<device_id>/<hlc>-<seq>.delta.enc`.
pub fn sync_byoc_roundtrip<T: ByocSyncTransport>(
    transport: &T,
    state: &mut SyncV2ReplicaState,
    enc_key: &[u8; SYNC_KEY_LEN],
    now_ms: u64,
) -> Result<ByocSyncReport, String> {
    let mut report = ByocSyncReport::default();

    let mut ckpts = transport.list_checkpoint_paths()?;
    ckpts.sort();
    if let Some(latest_ckpt_path) = ckpts.last().cloned() {
        let raw = transport.get_checkpoint_bytes(&latest_ckpt_path)?;
        let ckpt = unseal_checkpoint_v2(&raw, enc_key)?;
        state.apply_checkpoint(&ckpt, now_ms)?;
        report.checkpoint_applied = Some(latest_ckpt_path);
    }

    let delta_paths = transport.list_delta_paths()?;
    for path in delta_paths {
        if state.applied_delta_paths.contains(&path) {
            continue;
        }
        let raw = transport.get_delta_bytes(&path)?;
        let delta = unseal_delta_v2(&raw, enc_key)?;
        state.apply_delta(&delta, now_ms)?;
        state.applied_delta_paths.insert(path);
        report.deltas_pulled += 1;
    }

    if let Some(delta) = state.take_pending_delta(now_ms) {
        let rel_path = format_byoc_delta_rel_path(&state.device_id, &delta.hlc, delta.seq)?;
        let sealed = seal_delta_v2(&delta, enc_key)?;
        transport.put_delta_bytes(&rel_path, &sealed)?;
        state.applied_delta_paths.insert(rel_path.clone());
        report.delta_pushed = Some(rel_path);
    }

    Ok(report)
}

/// Writes an encrypted checkpoint under `AetherSyncV2/checkpoints/` and optionally prunes compacted deltas.
pub fn compact_byoc_checkpoint<T: ByocSyncTransport>(
    transport: &T,
    state: &mut SyncV2ReplicaState,
    enc_key: &[u8; SYNC_KEY_LEN],
    now_ms: u64,
    prune_deltas: bool,
) -> Result<(String, usize), String> {
    state.hlc.tick(now_ms);
    let ckpt = state.to_checkpoint();
    let rel_path = format_byoc_checkpoint_rel_path(&state.device_id, &ckpt.hlc)?;
    let sealed = seal_checkpoint_v2(&ckpt, enc_key)?;
    transport.put_checkpoint_bytes(&rel_path, &sealed)?;

    let mut pruned = 0usize;
    if prune_deltas {
        let to_prune: Vec<String> = state.applied_delta_paths.iter().cloned().collect();
        for delta_path in to_prune {
            transport.delete_object(&delta_path)?;
            pruned += 1;
        }
    }
    Ok((rel_path, pruned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{SpaceRouteBehavior, SpaceRouteMatchType, SpaceRoutingRule};
    use crate::sync::BookmarkNodeKind;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    fn temp_byoc_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("aether-byoc-{label}-{}", Uuid::new_v4()))
    }

    #[test]
    fn byoc_fs_two_device_offline_merge_converges_cycle_free_with_monotonic_passkeys() {
        let shared_dir = temp_byoc_dir("2dev");
        let transport_a = ByocFsTransport::new(&shared_dir).unwrap();
        let transport_b = ByocFsTransport::new(&shared_dir).unwrap();

        let ns = "ns_0123456789abcdef";
        let key = [0x5Au8; SYNC_KEY_LEN];

        let mut dev_a = SyncV2ReplicaState::new(ns, "dev-alpha").unwrap();
        let mut dev_b = SyncV2ReplicaState::new(ns, "dev-beta").unwrap();

        // Seed shared base folders f-a and f-b on Device A and push
        dev_a.upsert_bookmark_node(
            BookmarkNode {
                id: "f-a".into(),
                parent_id: None,
                kind: BookmarkNodeKind::Folder,
                title: "Folder A".into(),
                url: None,
                favicon: None,
                fractional_index: "000001".into(),
                created_at: 100,
                updated_at: HlcTimestamp::default(),
                move_ts: HlcTimestamp::default(),
                deleted: false,
            },
            1000,
        );
        dev_a.upsert_bookmark_node(
            BookmarkNode {
                id: "f-b".into(),
                parent_id: None,
                kind: BookmarkNodeKind::Folder,
                title: "Folder B".into(),
                url: None,
                favicon: None,
                fractional_index: "000002".into(),
                created_at: 100,
                updated_at: HlcTimestamp::default(),
                move_ts: HlcTimestamp::default(),
                deleted: false,
            },
            1001,
        );
        let r1 = sync_byoc_roundtrip(&transport_a, &mut dev_a, &key, 1002).unwrap();
        assert!(r1.delta_pushed.is_some());
        assert!(r1
            .delta_pushed
            .as_deref()
            .unwrap()
            .starts_with("AetherSyncV2/deltas/dev-alpha/"));
        assert!(r1.delta_pushed.as_deref().unwrap().ends_with(".delta.enc"));

        // Device B catches up initially
        let r2 = sync_byoc_roundtrip(&transport_b, &mut dev_b, &key, 1010).unwrap();
        assert_eq!(r2.deltas_pulled, 1);

        // Both devices go OFFLINE and perform concurrent conflicting operations!
        // 1. Opposing folder moves (A moves f-a under f-b at 2000; B moves f-b under f-a at 3000)
        dev_a.upsert_bookmark_node(
            BookmarkNode {
                id: "f-a".into(),
                parent_id: Some("f-b".into()),
                kind: BookmarkNodeKind::Folder,
                title: "Folder A".into(),
                url: None,
                favicon: None,
                fractional_index: "000001".into(),
                created_at: 100,
                updated_at: HlcTimestamp::default(),
                move_ts: HlcTimestamp::default(),
                deleted: false,
            },
            2000,
        );
        dev_b.upsert_bookmark_node(
            BookmarkNode {
                id: "f-b".into(),
                parent_id: Some("f-a".into()),
                kind: BookmarkNodeKind::Folder,
                title: "Folder B".into(),
                url: None,
                favicon: None,
                fractional_index: "000001".into(),
                created_at: 100,
                updated_at: HlcTimestamp::default(),
                move_ts: HlcTimestamp::default(),
                deleted: false,
            },
            3000,
        );

        // 2. Passkey monotonic sign_count: A signs in (sign_count = 42 at 2100), B renames (sign_count = 15 at 3100)
        dev_a.upsert_passkey(
            SyncedPasskeyEntry {
                credential_id: "cred-gh".into(),
                rp_id: "github.com".into(),
                user_id_b64: "dWlk".into(),
                user_name: "alice".into(),
                encrypted_private_key_b64: "ZW5j".into(),
                nonce_b64: "bm9uY2U=".into(),
                sign_count: 42,
                transports: vec!["internal".into()],
                updated_at: HlcTimestamp::default(),
                deleted: false,
            },
            2100,
        );
        dev_b.upsert_passkey(
            SyncedPasskeyEntry {
                credential_id: "cred-gh".into(),
                rp_id: "github.com".into(),
                user_id_b64: "dWlk".into(),
                user_name: "alice@work".into(),
                encrypted_private_key_b64: "ZW5j".into(),
                nonce_b64: "bm9uY2U=".into(),
                sign_count: 15,
                transports: vec!["internal".into()],
                updated_at: HlcTimestamp::default(),
                deleted: false,
            },
            3100,
        );

        // 3. Independent notes, tasks, vault entries, space rules, extensions, and Send-Tab
        dev_a.upsert_note(
            SyncedNote {
                id: "note-a".into(),
                title: "Alpha Note".into(),
                body_markdown: "Offline edit from A".into(),
                workspace_id: Some("ws-work".into()),
                pinned: true,
                tags: vec!["sync".into()],
                created_at: 2200,
                updated_at: HlcTimestamp::default(),
                deleted: false,
            },
            2200,
        );
        dev_b.upsert_task(
            SyncedTask {
                id: "task-b".into(),
                title: "Review PR".into(),
                completed: false,
                due_at: None,
                workspace_id: Some("ws-work".into()),
                url: Some("https://github.com/org/repo/pull/1".into()),
                priority: 1,
                created_at: 3200,
                updated_at: HlcTimestamp::default(),
                deleted: false,
            },
            3200,
        );
        dev_a.upsert_vault_entry(
            SyncedVaultEntry {
                id: "v-1".into(),
                encrypted_blob_b64: "YmxvYg==".into(),
                nonce_b64: "bm9uY2U=".into(),
                updated_at: HlcTimestamp::default(),
                deleted: false,
            },
            2300,
        );
        dev_b.upsert_space_rule(
            SyncedSpaceRule {
                rule: SpaceRoutingRule {
                    id: "sr-1".into(),
                    target_workspace_id: "ws-work".into(),
                    match_type: SpaceRouteMatchType::Domain,
                    pattern: "github.com".into(),
                    behavior: SpaceRouteBehavior::SwitchAndOpen,
                    enabled: true,
                    priority: 10,
                    label: None,
                },
                updated_at: HlcTimestamp::default(),
                deleted: false,
            },
            3300,
        );
        dev_a.upsert_extension(
            SyncedExtensionManifest {
                id: "ext-ubo".into(),
                chromium_id: Some("cjpalhdlnbpafiamejdnhcphjbkeiagm".into()),
                name: "uBlock Origin".into(),
                version: "1.62.0".into(),
                enabled: true,
                pinned_to_toolbar: true,
                update_url: None,
                updated_at: HlcTimestamp::default(),
                deleted: false,
            },
            2400,
        );
        dev_a
            .queue_send_tab(
                SendTabPayload {
                    id: "st-a2b".into(),
                    url: "https://doc.rust-lang.org/".into(),
                    title: "The Rust Book".into(),
                    sender_device_id: "dev-alpha".into(),
                    target_device_id: Some("dev-beta".into()),
                    target_workspace_id: None,
                    sent_at_ms: 2500,
                },
                2500,
            )
            .unwrap();

        // Both devices flush their append-only deltas into the shared cloud folder
        let push_a = sync_byoc_roundtrip(&transport_a, &mut dev_a, &key, 4000).unwrap();
        let push_b = sync_byoc_roundtrip(&transport_b, &mut dev_b, &key, 4001).unwrap();
        assert!(push_a.delta_pushed.is_some());
        assert!(push_b.delta_pushed.is_some());
        assert_ne!(push_a.delta_pushed, push_b.delta_pushed);

        // Now Device A pulls B's delta, and Device B already pulled A's delta on its roundtrip (or pulls again)
        let pull_a = sync_byoc_roundtrip(&transport_a, &mut dev_a, &key, 5000).unwrap();
        let pull_b = sync_byoc_roundtrip(&transport_b, &mut dev_b, &key, 5001).unwrap();
        assert_eq!(pull_a.deltas_pulled, 1);
        assert_eq!(pull_b.deltas_pulled, 0); // already pulled during push_b!

        // Both replicas MUST have converged identically!
        assert_eq!(dev_a.bookmark_nodes, dev_b.bookmark_nodes);
        assert!(!bookmark_tree_has_cycle(&dev_a.bookmark_nodes));
        assert_eq!(dev_a.passkeys, dev_b.passkeys);
        assert_eq!(dev_a.passkeys["cred-gh"].sign_count, 42);
        assert_eq!(dev_a.passkeys["cred-gh"].user_name, "alice@work");
        assert_eq!(dev_a.notes, dev_b.notes);
        assert_eq!(dev_a.tasks, dev_b.tasks);
        assert_eq!(dev_a.vault_entries, dev_b.vault_entries);
        assert_eq!(dev_a.space_rules, dev_b.space_rules);
        assert_eq!(dev_a.extensions, dev_b.extensions);
        assert_eq!(dev_a.send_tab_inbox, dev_b.send_tab_inbox);
        assert!(dev_b.send_tab_inbox.contains_key("st-a2b"));

        // Checkpoint compaction + cold-start Device C catch-up
        let (ckpt_path, pruned) =
            compact_byoc_checkpoint(&transport_a, &mut dev_a, &key, 6000, true).unwrap();
        assert!(ckpt_path.starts_with("AetherSyncV2/checkpoints/"));
        assert!(ckpt_path.ends_with(".ckpt.enc"));
        assert_eq!(pruned, 3);
        assert!(transport_a.list_delta_paths().unwrap().is_empty());

        let mut dev_c = SyncV2ReplicaState::new(ns, "dev-gamma").unwrap();
        let catchup_c = sync_byoc_roundtrip(&transport_a, &mut dev_c, &key, 7000).unwrap();
        assert_eq!(
            catchup_c.checkpoint_applied.as_deref(),
            Some(ckpt_path.as_str())
        );
        assert_eq!(dev_c.bookmark_nodes, dev_a.bookmark_nodes);
        assert_eq!(dev_c.passkeys, dev_a.passkeys);
        assert_eq!(dev_c.notes, dev_a.notes);

        let _ = fs::remove_dir_all(&shared_dir);
    }

    #[test]
    fn byoc_fs_rejects_traversal_and_corrupt_paths() {
        let dir = temp_byoc_dir("sec");
        let transport = ByocFsTransport::new(&dir).unwrap();
        assert!(transport
            .put_delta_bytes("AetherSyncV2/deltas/../evil/001.delta.enc", b"x")
            .is_err());
        assert!(transport
            .put_delta_bytes("outside/deltas/dev/001.delta.enc", b"x")
            .is_err());
        assert!(transport
            .get_delta_bytes("AetherSyncV2/deltas/dev/bad.txt")
            .is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn byoc_webdav_ssrf_validation_rejects_unsafe_urls() {
        assert!(
            ByocWebDavTransport::new("http://dav.example.com", ByocWebDavAuth::None, None).is_err()
        );
        assert!(ByocWebDavTransport::new(
            "https://user:pass@dav.example.com",
            ByocWebDavAuth::None,
            None
        )
        .is_err());
        assert!(
            ByocWebDavTransport::new("https://127.0.0.1/dav", ByocWebDavAuth::None, None).is_err()
        );
        assert!(ByocWebDavTransport::new(
            "https://169.254.169.254/latest",
            ByocWebDavAuth::None,
            None
        )
        .is_err());
        assert!(ByocWebDavTransport::new(
            "https://[::ffff:127.0.0.1]/dav",
            ByocWebDavAuth::None,
            None
        )
        .is_err());
        assert!(
            ByocWebDavTransport::new("https://localhost/dav", ByocWebDavAuth::None, None).is_err()
        );
        assert_eq!(
            ByocWebDavTransport::validate_url_syntax(
                "https://dav.example.com:8443/remote.php/dav/"
            )
            .unwrap(),
            "https://dav.example.com:8443/remote.php/dav"
        );
    }

    #[test]
    fn byoc_webdav_roundtrip_over_mock_tcp_server() {
        let store: Arc<Mutex<BTreeMap<String, Vec<u8>>>> = Arc::new(Mutex::new(BTreeMap::new()));
        let store_srv = Arc::clone(&store);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let _ = listener.set_nonblocking(true);

        let srv = std::thread::spawn(move || {
            while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut req_line = String::new();
                        if reader.read_line(&mut req_line).is_err() || req_line.is_empty() {
                            continue;
                        }
                        let mut parts = req_line.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let path = parts.next().unwrap_or("/");
                        let mut content_len = 0usize;
                        let mut auth_hdr = String::new();
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).is_err() {
                                break;
                            }
                            let trimmed = line.trim_end_matches(['\r', '\n']);
                            if trimmed.is_empty() {
                                break;
                            }
                            if let Some((k, v)) = trimmed.split_once(':') {
                                if k.eq_ignore_ascii_case("content-length") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                } else if k.eq_ignore_ascii_case("authorization") {
                                    auth_hdr = v.trim().to_string();
                                }
                            }
                        }
                        let mut body = vec![0u8; content_len];
                        if content_len > 0 {
                            let _ = std::io::Read::read_exact(&mut reader, &mut body);
                        }
                        if auth_hdr != "Bearer dav-secret" {
                            let _ = stream.write_all(
                                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                            continue;
                        }

                        let clean_path = path.trim_start_matches('/').to_string();
                        match method {
                            "MKCOL" => {
                                let _ = stream.write_all(
                                    b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                );
                            }
                            "PUT" => {
                                store_srv.lock().unwrap().insert(clean_path, body);
                                let _ = stream.write_all(
                                    b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                );
                            }
                            "GET" => {
                                let guard = store_srv.lock().unwrap();
                                if let Some(data) = guard.get(&clean_path) {
                                    let hdr = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        data.len()
                                    );
                                    let _ = stream.write_all(hdr.as_bytes());
                                    let _ = stream.write_all(data);
                                } else {
                                    let _ = stream.write_all(
                                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                    );
                                }
                            }
                            "PROPFIND" => {
                                let prefix = clean_path.trim_end_matches('/');
                                let guard = store_srv.lock().unwrap();
                                let mut children = BTreeSet::new();
                                for key in guard.keys() {
                                    if let Some(rest) = key.strip_prefix(&format!("{prefix}/")) {
                                        let seg = rest.split('/').next().unwrap_or("");
                                        if !seg.is_empty() {
                                            children.insert(format!("/{prefix}/{seg}"));
                                        }
                                    }
                                }
                                let mut xml = String::from(
                                    r#"<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:">"#,
                                );
                                xml.push_str(&format!(
                                    "<D:response><D:href>/{prefix}/</D:href></D:response>"
                                ));
                                for child in children {
                                    xml.push_str(&format!(
                                        "<D:response><D:href>{child}</D:href></D:response>"
                                    ));
                                }
                                xml.push_str("</D:multistatus>");
                                let hdr = format!(
                                    "HTTP/1.1 207 Multi-Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    xml.len()
                                );
                                let _ = stream.write_all(hdr.as_bytes());
                                let _ = stream.write_all(xml.as_bytes());
                            }
                            "DELETE" => {
                                store_srv.lock().unwrap().remove(&clean_path);
                                let _ = stream.write_all(
                                    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                );
                            }
                            _ => {
                                let _ = stream.write_all(
                                    b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                );
                            }
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let dav = ByocWebDavTransport::new_for_test(
            format!("http://{addr}/dav"),
            ByocWebDavAuth::Bearer("dav-secret".into()),
        );
        let key = [0x33u8; SYNC_KEY_LEN];
        let mut dev_a = SyncV2ReplicaState::new("ns-dav", "dev-a").unwrap();
        let mut dev_b = SyncV2ReplicaState::new("ns-dav", "dev-b").unwrap();

        dev_a.upsert_note(
            SyncedNote {
                id: "n-dav".into(),
                title: "WebDAV Note".into(),
                body_markdown: "Synced via Nextcloud WebDAV".into(),
                workspace_id: None,
                pinned: false,
                tags: vec![],
                created_at: 1000,
                updated_at: HlcTimestamp::default(),
                deleted: false,
            },
            1000,
        );

        let r_a = sync_byoc_roundtrip(&dav, &mut dev_a, &key, 1100).unwrap();
        assert!(r_a.delta_pushed.is_some());
        let r_b = sync_byoc_roundtrip(&dav, &mut dev_b, &key, 1200).unwrap();
        assert_eq!(r_b.deltas_pulled, 1);
        assert_eq!(dev_b.notes["n-dav"].title, "WebDAV Note");

        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        srv.join().unwrap();
    }
}
