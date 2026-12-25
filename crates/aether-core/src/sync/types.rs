//! Core Sync v1 data models, local state representation, and snapshot helpers.

use std::collections::BTreeMap;
use std::net::SocketAddr;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use crate::models::{now_millis, HistoryEntry, SavedTab};

use super::crypto::derive_deterministic_sync_salt;
use super::{SYNC_KEY_LEN, SYNC_SCRYPT_LOG_N, SYNC_SCRYPT_P, SYNC_SCRYPT_R};

pub(super) fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncKdfMeta {
    pub algorithm: String,
    pub salt: String,
    pub log_n: u8,
    pub r: u32,
    pub p: u32,
    pub key_len: usize,
}

impl SyncKdfMeta {
    pub fn new_scrypt(salt: &[u8]) -> Self {
        Self {
            algorithm: "scrypt".to_string(),
            salt: B64.encode(salt),
            log_n: SYNC_SCRYPT_LOG_N,
            r: SYNC_SCRYPT_R,
            p: SYNC_SCRYPT_P,
            key_len: SYNC_KEY_LEN,
        }
    }

    /// Builds `SyncKdfMeta` using the deterministic pairing salt derived from `secret`.
    pub fn new_deterministic_scrypt(secret: &str) -> Self {
        let salt = derive_deterministic_sync_salt(secret);
        Self::new_scrypt(&salt)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncEnvelope {
    pub version: u32,
    pub namespace_id: String,
    pub device_id: String,
    pub revision: u64,
    pub created_at_ms: u64,
    pub kdf: SyncKdfMeta,
    pub nonce: String,
    pub ciphertext: String,
    pub integrity_mac: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRecord<T> {
    pub id: String,
    pub updated_at: u64,
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<u64>,
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<T>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncCollectionsConfig {
    pub bookmarks: bool,
    pub settings: bool,
    pub workspaces: bool,
    pub reading_list: bool,
    #[serde(default)]
    pub history: bool,
    #[serde(default)]
    pub open_tabs: bool,
    #[serde(default)]
    pub vault: bool,
}

/// Alias for entity-selection flags controlling which sync collections are included.
pub type SyncEntitySelection = SyncCollectionsConfig;

impl Default for SyncCollectionsConfig {
    fn default() -> Self {
        Self {
            bookmarks: true,
            settings: true,
            workspaces: true,
            reading_list: true,
            history: false,
            open_tabs: false,
            vault: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedBookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub folder: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedWorkspace {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub partition: String,
    #[serde(default)]
    pub strict_isolation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_override: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedReadingListItem {
    pub id: String,
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub added_at: u64,
    pub is_read: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncSnapshot {
    pub bookmarks: BTreeMap<String, SyncRecord<SyncedBookmark>>,
    pub settings: BTreeMap<String, SyncRecord<serde_json::Value>>,
    pub workspaces: BTreeMap<String, SyncRecord<SyncedWorkspace>>,
    pub reading_list: BTreeMap<String, SyncRecord<SyncedReadingListItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<HistoryEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_tabs: Option<Vec<SavedTab>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_envelope_json: Option<String>,
}

/// Alias for the decrypted sync payload carried inside `SyncEnvelope`.
pub type SyncPayload = SyncSnapshot;

fn history_entry_eq(a: &HistoryEntry, b: &HistoryEntry) -> bool {
    a.id == b.id
        && a.url == b.url
        && a.title == b.title
        && a.favicon == b.favicon
        && a.visit_count == b.visit_count
        && a.last_visited_at == b.last_visited_at
        && a.workspace_id == b.workspace_id
}

fn saved_tab_eq(a: &SavedTab, b: &SavedTab) -> bool {
    a.id == b.id
        && a.url == b.url
        && a.title == b.title
        && a.favicon == b.favicon
        && a.is_pinned == b.is_pinned
        && a.is_muted == b.is_muted
        && a.group_id == b.group_id
        && a.workspace_id == b.workspace_id
        && a.zoom_factor.to_bits() == b.zoom_factor.to_bits()
        && a.scroll_y == b.scroll_y
        && a.island_id == b.island_id
}

impl PartialEq for SyncSnapshot {
    fn eq(&self, other: &Self) -> bool {
        let hist_eq = match (&self.history, &other.history) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| history_entry_eq(x, y))
            }
            _ => false,
        };
        let tabs_eq = match (&self.open_tabs, &other.open_tabs) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| saved_tab_eq(x, y))
            }
            _ => false,
        };
        self.bookmarks == other.bookmarks
            && self.settings == other.settings
            && self.workspaces == other.workspaces
            && self.reading_list == other.reading_list
            && hist_eq
            && tabs_eq
            && self.vault_envelope_json == other.vault_envelope_json
    }
}

impl Eq for SyncSnapshot {}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCounts {
    pub bookmarks: usize,
    pub settings: usize,
    pub workspaces: usize,
    pub reading_list: usize,
    #[serde(default)]
    pub history: usize,
    #[serde(default)]
    pub open_tabs: usize,
    #[serde(default)]
    pub vault: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncLocalState {
    pub device_id: String,
    pub revision: u64,
    pub collections: SyncCollectionsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_bearer_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_root_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<SyncKdfMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_etag: Option<String>,
    #[serde(default)]
    pub last_remote_revision: u64,
    #[serde(default = "default_true")]
    pub auto_sync_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub records: SyncSnapshot,
}

impl Default for SyncLocalState {
    fn default() -> Self {
        Self {
            device_id: Uuid::new_v4().to_string(),
            revision: 0,
            collections: SyncCollectionsConfig::default(),
            endpoint_url: None,
            encrypted_bearer_token: None,
            encrypted_root_key: None,
            kdf: None,
            namespace_id: None,
            remote_etag: None,
            last_remote_revision: 0,
            auto_sync_enabled: true,
            last_sync_at: None,
            last_error: None,
            records: SyncSnapshot::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub configured: bool,
    pub device_id: String,
    pub namespace_id: Option<String>,
    pub revision: u64,
    pub collections: SyncCollectionsConfig,
    pub endpoint_url: Option<String>,
    pub has_bearer_token: bool,
    #[serde(default)]
    pub unauthenticated_endpoint: bool,
    #[serde(default)]
    pub auto_sync_enabled: bool,
    pub last_sync_at: Option<u64>,
    pub last_error: Option<String>,
    pub syncing: bool,
}

impl SyncLocalState {
    pub fn has_key_configured(&self) -> bool {
        self.encrypted_root_key.is_some() && self.kdf.is_some() && self.namespace_id.is_some()
    }

    pub fn has_endpoint_configured(&self) -> bool {
        self.endpoint_url
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    /// Returns `true` when automatic background BYOS sync is enabled and both key + endpoint are configured.
    pub fn is_auto_sync_ready(&self) -> bool {
        self.auto_sync_enabled && self.has_key_configured() && self.has_endpoint_configured()
    }

    pub fn to_status(&self, syncing: bool) -> SyncStatus {
        let configured = self.has_key_configured();
        let has_endpoint = self.has_endpoint_configured();
        let has_bearer_token = self
            .encrypted_bearer_token
            .as_deref()
            .is_some_and(|s| !s.is_empty());
        SyncStatus {
            configured,
            device_id: self.device_id.clone(),
            namespace_id: self.namespace_id.clone(),
            revision: self.revision,
            collections: self.collections.clone(),
            endpoint_url: self.endpoint_url.clone(),
            has_bearer_token,
            unauthenticated_endpoint: has_endpoint && !has_bearer_token,
            auto_sync_enabled: self.is_auto_sync_ready(),
            last_sync_at: self.last_sync_at,
            last_error: self.last_error.clone(),
            syncing,
        }
    }
}

pub struct SyncSubkeys {
    pub enc_key: Zeroizing<[u8; SYNC_KEY_LEN]>,
    pub mac_key: Zeroizing<[u8; SYNC_KEY_LEN]>,
    pub delta_v2_key: Zeroizing<[u8; SYNC_KEY_LEN]>,
    pub checkpoint_v2_key: Zeroizing<[u8; SYNC_KEY_LEN]>,
    pub send_tab_key: Zeroizing<[u8; SYNC_KEY_LEN]>,
    pub namespace_id: String,
}

#[derive(Debug, Clone)]
pub struct ValidatedSyncEndpoint {
    pub base_url: String,
    pub host: String,
    pub port: u16,
    pub pinned_addrs: Vec<SocketAddr>,
}

/// Counts active (non-deleted) records in a `SyncSnapshot`.
pub fn count_active_records(snapshot: &SyncSnapshot) -> SyncCounts {
    SyncCounts {
        bookmarks: snapshot.bookmarks.values().filter(|r| !r.deleted).count(),
        settings: snapshot.settings.values().filter(|r| !r.deleted).count(),
        workspaces: snapshot.workspaces.values().filter(|r| !r.deleted).count(),
        reading_list: snapshot
            .reading_list
            .values()
            .filter(|r| !r.deleted)
            .count(),
        history: snapshot.history.as_ref().map_or(0, Vec::len),
        open_tabs: snapshot.open_tabs.as_ref().map_or(0, Vec::len),
        vault: usize::from(snapshot.vault_envelope_json.is_some()),
    }
}

/// Convenience helper returning current epoch milliseconds.
pub fn sync_now_millis() -> u64 {
    now_millis()
}

/// Zeroizes a heap-allocated `String` in place so sensitive secrets are cleared from RAM.
pub fn zeroize_sync_string(s: &mut String) {
    s.zeroize();
}

/// Zeroizes a mutable byte slice in place using `zeroize::Zeroize`.
pub fn zeroize_sync_bytes(bytes: &mut [u8]) {
    bytes.zeroize();
}
