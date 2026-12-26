//! Zero-knowledge End-to-End Encrypted (E2EE) Sync Engine for Aether Browser v2.8.
//!
//! Provides:
//! - `scrypt` key derivation (`log_n = 17` prod / `12` test, bounded to `<= 256 MiB`)
//! - RFC 5869 `HKDF-SHA256` subkey expansion (`enc_key`, `mac_key`, opaque `namespace_id`)
//! - Versioned `SyncEnvelope` v1 (`AES-256-GCM` + canonical AAD + `HMAC-SHA256`, `<= 32 MiB`)
//! - Deterministic LWW + Tombstone CRDT merge across `Bookmarks`, `Settings` (excluding
//!   DPAPI secrets & local OS paths), `Workspaces` (excluding `is_private == true`), and `ReadingList`
//! - Local `.aethersync` atomic bundle export/import
//! - Optional BYOS HTTPS endpoint client with `aether_core::net::is_ssrf_blocked_ip`,
//!   pre-dial DNS pinning, `redirects(0)`, and `ETag` / `If-Match` optimistic concurrency

mod byos;
mod crypto;
mod delta_v2;
mod merge;
mod persistence;
mod reconcile;
mod relay_v2;
mod sanitize;
mod types;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use byos::{
    compute_byos_412_backoff, sync_with_byos_with_agent, sync_with_byos_with_agent_opts,
    ByosSyncOpts,
};
pub use byos::{
    sync_with_byos, validate_remote_revision, validate_sync_endpoint_syntax,
    validate_sync_endpoint_url,
};

pub use crypto::{
    build_sync_aad, compute_envelope_mac, constant_time_eq, derive_deterministic_sync_salt,
    derive_sync_format_key, derive_sync_pairing_keys, derive_sync_root_key, derive_sync_subkeys,
    generate_random_sync_keys, generate_recovery_secret, hkdf_sha256_expand, hkdf_sha256_extract,
    is_kdf_downgrade, normalize_sync_secret, open_envelope_with_passphrase,
    open_envelope_with_root_key, parse_and_normalize_recovery_secret,
    parse_and_validate_envelope_bytes, random_sync_salt, seal_snapshot_with_passphrase,
    seal_snapshot_with_root_key, validate_envelope_structure, validate_scrypt_params,
    validate_sync_kdf_meta,
};

pub use delta_v2::{
    bookmark_tree_has_cycle, merge_bookmark_trees, migrate_flat_bookmarks_to_tree, seal_delta_v2,
    unseal_delta_v2, validate_pairing_code, would_bookmark_move_create_cycle, BookmarkNode,
    BookmarkNodeKind, HlcTimestamp, SendTabPayload, SyncDeltaV2, SyncedExtensionManifest,
    SyncedNote, SyncedPasskeyEntry, SyncedSpaceRule, SyncedTask, SyncedVaultEntry,
    CROCKFORD_BASE32_ALPHABET, SYNC_DELTA_V2_MAGIC, SYNC_DELTA_V2_VERSION,
};
#[cfg(test)]
pub use delta_v2::{byoc_delta_rel_path, generate_pairing_code};

pub use merge::{
    effective_record_ts, filter_snapshot_by_collections, merge_record, merge_snapshots,
    prune_expired_tombstones,
};

pub use persistence::{
    load_sync_state, read_sync_bundle_file, save_sync_state, seal_bearer_token_dpapi,
    seal_root_key_dpapi, secure_wipe_file, unseal_bearer_token_dpapi, unseal_root_key_dpapi,
    wipe_sync_state_file, write_sync_bundle_atomic,
};

pub use reconcile::reconcile_local_storage;

pub use relay_v2::{
    build_joiner_hello, complete_initiator_bundle, decode_pairing_bundle_root_key,
    derive_pairing_auth_key, derive_relay_bearer_token, generate_pairing_secret,
    open_initiator_bundle, open_send_tab_payload, random_sync_root_key, seal_send_tab_payload,
    validate_pairing_secret, validate_relay_url, validate_relay_url_syntax, verify_joiner_hello,
    InitiatorBundleMessage, JoinerHelloMessage, PairCreateResponse, PairDeleteResponse,
    PairGetMsgResponse, PairPostMsgResponse, PairingKeyBundle, PollSentTabsResponse,
    PullDeltasResponse, PushDeltaResponse, PutCheckpointOutcome, PutCheckpointResponse,
    RelayCheckpoint, RelayDeltaRecord, RelayHealthResponse, RelayPairingMessage, RelaySendTabItem,
    RelaySendTabUpload, SendTabUploadResponse, SyncRelayV2Client, X25519KeypairBytes,
    PAIRING_SECRET_CHARS,
};
#[cfg(test)]
pub use relay_v2::{open_pairing_bundle, seal_pairing_bundle};

pub(crate) use sanitize::collect_private_workspace_ids;
pub use sanitize::{
    is_private_partition_or_workspace, is_safe_ai_endpoint_url, is_safe_synced_url,
    sanitize_delta_v2_fields, sanitize_delta_v2_fields_with_private_workspaces,
    sanitize_snapshot_on_import, sanitize_sync_extension_update_url, sanitize_sync_note_text,
    sanitize_sync_task_url, sanitize_synced_favicon,
};

pub use types::{
    count_active_records, sync_now_millis, zeroize_sync_bytes, zeroize_sync_string,
    SyncCollectionsConfig, SyncCounts, SyncEntitySelection, SyncEnvelope, SyncKdfMeta,
    SyncLocalState, SyncPayload, SyncRecord, SyncSnapshot, SyncStatus, SyncSubkeys, SyncedBookmark,
    SyncedReadingListItem, SyncedWorkspace, ValidatedSyncEndpoint,
};

pub const SYNC_ENVELOPE_VERSION: u32 = 1;
pub const MIN_SYNC_PASSPHRASE_LEN: usize = 12;
pub const MAX_SYNC_BUNDLE_BYTES: usize = 32 * 1024 * 1024;
pub const TOMBSTONE_TTL_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[cfg(not(test))]
pub const SYNC_SCRYPT_LOG_N: u8 = 17;
#[cfg(test)]
pub const SYNC_SCRYPT_LOG_N: u8 = 12;

pub const SYNC_SCRYPT_R: u32 = 8;
pub const SYNC_SCRYPT_P: u32 = 1;
pub const MIN_SCRYPT_LOG_N: u8 = 12;
pub const MAX_SCRYPT_LOG_N: u8 = 18;
pub const MIN_SCRYPT_R: u32 = 1;
pub const MAX_SCRYPT_R: u32 = 8;
pub const MIN_SCRYPT_P: u32 = 1;
pub const MAX_SCRYPT_P: u32 = 4;
pub const MAX_SCRYPT_MEM_BYTES: u64 = 256 * 1024 * 1024;

pub const SYNC_KEY_LEN: usize = 32;
pub const SYNC_SALT_LEN: usize = 32;
pub const SYNC_MIN_SALT_LEN: usize = 16;
pub const SYNC_MAX_SALT_LEN: usize = 128;
pub const SYNC_NONCE_LEN: usize = 12;

pub(super) const BYOS_HTTP_TIMEOUT_SECS: u64 = 15;
pub(super) const BYOS_PUT_MAX_ATTEMPTS: usize = 3;
pub(super) const BYOS_412_BACKOFF_MIN_MS: u64 = 150;
pub(super) const BYOS_412_BACKOFF_MAX_MS: u64 = 1200;
pub(super) const SYNC_STATE_MAGIC_PREFIX: &str = "AETHERSYNCSTATE1:";

pub(super) const SYNCED_SETTINGS_KEYS: &[&str] = &[
    "theme",
    "accentId",
    "customAccentHex",
    "tabLayout",
    "chromeStyle",
    "framedCanvas",
    "defaultSearchEngineId",
    "homepageUrl",
    "newTabPage",
    "restoreSessionOnStartup",
    "showBookmarksBar",
    "compactMode",
    "defaultZoomFactor",
    "askWhereToSave",
    "language",
    "customSearchEngines",
    "userAgentPreset",
    "eco",
    "shield",
    "tunnel",
    "mouseGesturesEnabled",
    "autoTabIslands",
    "sidebarApps",
    "ntpWidgets",
    "resourceLimiter",
    "autoCheckUpdates",
    "highContrast",
    "themeScheduleEnabled",
    "themeScheduleLightStart",
    "themeScheduleDarkStart",
    "themeScheduleLightTheme",
    "themeScheduleDarkTheme",
    "vaultAutoLockMinutes",
    "shortcutOverrides",
    "micaBackdrop",
    "extensionsEnabled",
    "personaPreset",
    "aiPosture",
    "studioPalette",
    "tabStripScope",
    "sidebarAutoHide",
    "todayAutoArchiveHours",
    "globalLauncherEnabled",
    "gestureBindings",
    "aetherMods",
];
