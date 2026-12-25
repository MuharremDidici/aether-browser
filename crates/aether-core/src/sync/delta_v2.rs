//! Aether Sync v2: HLC, Kleppmann MovableTree CRDT, per-entry vault/passkeys,
//! notes/tasks/space-rules/extensions/send-tab, BYOC delta v2 (`zstd` + AEAD), and pairing codes.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::models::Bookmark;

use super::crypto::{constant_time_eq, derive_sync_format_key};
use super::sanitize::{
    collect_private_workspace_ids, is_safe_synced_url,
    sanitize_delta_v2_fields_with_private_workspaces, sanitize_synced_favicon,
};
use super::types::default_true;
use super::{MAX_SYNC_BUNDLE_BYTES, SYNC_KEY_LEN, SYNC_NONCE_LEN};
use crate::crypto_util::hex_encode;

pub const SYNC_DELTA_V2_VERSION: u32 = 2;
pub const SYNC_DELTA_V2_MAGIC: &[u8; 4] = b"AED2";
pub const CROCKFORD_BASE32_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const MAX_DECOMPRESSED_DELTA_BYTES: usize = MAX_SYNC_BUNDLE_BYTES;

/// Hybrid Logical Clock (HLC) timestamp with deterministic total order `(physical_ms, logical, node_id)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HlcTimestamp {
    pub physical_ms: u64,
    pub logical: u32,
    pub node_id: String,
}

impl HlcTimestamp {
    pub fn new(physical_ms: u64, logical: u32, node_id: impl Into<String>) -> Self {
        Self {
            physical_ms,
            logical,
            node_id: node_id.into(),
        }
    }

    /// Advances the local HLC on a local event at wall-clock `now_ms`.
    pub fn tick(&mut self, now_ms: u64) -> Self {
        if now_ms > self.physical_ms {
            self.physical_ms = now_ms;
            self.logical = 0;
        } else {
            self.logical = self.logical.saturating_add(1);
        }
        self.clone()
    }

    /// Updates the local HLC upon receiving a `remote` timestamp at wall-clock `now_ms`.
    pub fn receive(&mut self, remote: &Self, now_ms: u64) -> Self {
        let max_phys = self.physical_ms.max(remote.physical_ms).max(now_ms);
        if max_phys == self.physical_ms && max_phys == remote.physical_ms {
            self.logical = self.logical.max(remote.logical).saturating_add(1);
        } else if max_phys == self.physical_ms {
            self.logical = self.logical.saturating_add(1);
        } else if max_phys == remote.physical_ms {
            self.physical_ms = remote.physical_ms;
            self.logical = remote.logical.saturating_add(1);
        } else {
            self.physical_ms = now_ms;
            self.logical = 0;
        }
        self.clone()
    }
}

/// Kind of node in the Sync v2 hierarchical bookmark tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BookmarkNodeKind {
    Folder,
    #[default]
    Bookmark,
}

/// Kleppmann MovableTree bookmark/folder CRDT node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkNode {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub kind: BookmarkNodeKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    #[serde(default)]
    pub fractional_index: String,
    #[serde(default)]
    pub created_at: u64,
    pub updated_at: HlcTimestamp,
    pub move_ts: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Checks whether setting `node_id`'s parent to `new_parent_id` would introduce a cycle.
pub fn would_bookmark_move_create_cycle(
    nodes: &BTreeMap<String, BookmarkNode>,
    node_id: &str,
    new_parent_id: Option<&str>,
) -> bool {
    let mut cursor = new_parent_id;
    let mut steps = 0usize;
    let max_steps = nodes.len().saturating_add(2);
    while let Some(pid) = cursor {
        if pid == node_id {
            return true;
        }
        steps += 1;
        if steps > max_steps {
            return true;
        }
        cursor = nodes.get(pid).and_then(|n| n.parent_id.as_deref());
    }
    false
}

/// Returns `true` if any node in `nodes` participates in a parent cycle.
pub fn bookmark_tree_has_cycle(nodes: &BTreeMap<String, BookmarkNode>) -> bool {
    for id in nodes.keys() {
        let mut slow = nodes.get(id).and_then(|n| n.parent_id.as_deref());
        let mut fast = slow
            .and_then(|p| nodes.get(p))
            .and_then(|n| n.parent_id.as_deref());
        let mut steps = 0usize;
        while let (Some(s), Some(f)) = (slow, fast) {
            if s == f || s == id || f == id || steps > nodes.len() {
                return true;
            }
            slow = nodes.get(s).and_then(|n| n.parent_id.as_deref());
            fast = nodes
                .get(f)
                .and_then(|n| n.parent_id.as_deref())
                .and_then(|p| nodes.get(p))
                .and_then(|n| n.parent_id.as_deref());
            steps += 1;
        }
    }
    false
}

fn sanitize_bookmark_node(mut node: BookmarkNode) -> Option<BookmarkNode> {
    if node.id.trim().is_empty() {
        return None;
    }
    if node.parent_id.as_deref() == Some(node.id.as_str()) {
        node.parent_id = None;
    }
    if node.kind == BookmarkNodeKind::Bookmark {
        let url = node.url.as_deref()?.trim();
        if !is_safe_synced_url(url, true) {
            return None;
        }
        node.url = Some(url.to_string());
    } else {
        node.url = None;
    }
    node.favicon = sanitize_synced_favicon(&node.favicon);
    Some(node)
}

/// Merges two `BookmarkNode` MovableTree maps deterministically.
///
/// Metadata fields follow LWW on `updated_at`, while tree structure (`parent_id`, `fractional_index`)
/// replays `move_ts` in strict ascending HLC total order, ignoring any move that would create a cycle
/// (Kleppmann's cycle-free MovableTree invariant). Guaranteed commutative, associative, and idempotent.
pub fn merge_bookmark_trees(
    local: &BTreeMap<String, BookmarkNode>,
    remote: &BTreeMap<String, BookmarkNode>,
) -> BTreeMap<String, BookmarkNode> {
    let mut merged: BTreeMap<String, BookmarkNode> = BTreeMap::new();
    let all_ids: std::collections::BTreeSet<&String> = local.keys().chain(remote.keys()).collect();

    struct MoveCandidate<'a> {
        move_ts: &'a HlcTimestamp,
        id: &'a str,
        parent_id: Option<String>,
        fractional_index: String,
    }
    let mut moves: Vec<MoveCandidate<'_>> = Vec::new();

    for id in all_ids {
        let l = local.get(id).cloned().and_then(sanitize_bookmark_node);
        let r = remote.get(id).cloned().and_then(sanitize_bookmark_node);
        let winner = match (l, r) {
            (Some(ln), Some(rn)) => {
                // Collect both move candidates so causal order replay resolves concurrent cycles identically.
                moves.push(MoveCandidate {
                    move_ts: &local[id].move_ts,
                    id: id.as_str(),
                    parent_id: ln.parent_id.clone(),
                    fractional_index: ln.fractional_index.clone(),
                });
                moves.push(MoveCandidate {
                    move_ts: &remote[id].move_ts,
                    id: id.as_str(),
                    parent_id: rn.parent_id.clone(),
                    fractional_index: rn.fractional_index.clone(),
                });
                if ln.updated_at >= rn.updated_at {
                    ln
                } else {
                    rn
                }
            }
            (Some(n), None) => {
                moves.push(MoveCandidate {
                    move_ts: &local[id].move_ts,
                    id: id.as_str(),
                    parent_id: n.parent_id.clone(),
                    fractional_index: n.fractional_index.clone(),
                });
                n
            }
            (None, Some(n)) => {
                moves.push(MoveCandidate {
                    move_ts: &remote[id].move_ts,
                    id: id.as_str(),
                    parent_id: n.parent_id.clone(),
                    fractional_index: n.fractional_index.clone(),
                });
                n
            }
            (None, None) => continue,
        };
        let mut base = winner;
        base.parent_id = None;
        merged.insert(id.clone(), base);
    }

    moves.sort_by(|a, b| {
        a.move_ts
            .cmp(b.move_ts)
            .then_with(|| a.id.cmp(b.id))
            .then_with(|| a.parent_id.cmp(&b.parent_id))
            .then_with(|| a.fractional_index.cmp(&b.fractional_index))
    });

    for mv in moves {
        let valid_parent = mv
            .parent_id
            .as_deref()
            .filter(|pid| merged.contains_key(*pid));
        if !would_bookmark_move_create_cycle(&merged, mv.id, valid_parent) {
            if let Some(node) = merged.get_mut(mv.id) {
                node.parent_id = valid_parent.map(str::to_string);
                node.fractional_index = mv.fractional_index;
                node.move_ts = mv.move_ts.clone();
            }
        }
    }

    merged
}

/// Migrates flat v1 `Bookmark` items (using `Bookmark.folder`) into a cycle-free Sync v2
/// [`BookmarkNode`] tree with deterministic folder IDs and fractional sibling ordering.
pub fn migrate_flat_bookmarks_to_tree(
    bookmarks: &[Bookmark],
    device_id: &str,
    now_ms: u64,
) -> BTreeMap<String, BookmarkNode> {
    let mut tree = BTreeMap::new();
    let mut folder_ids: BTreeMap<String, String> = BTreeMap::new();
    let mut folder_child_counts: HashMap<Option<String>, usize> = HashMap::new();

    for bm in bookmarks {
        if bm.id.trim().is_empty() || !is_safe_synced_url(&bm.url, true) {
            continue;
        }
        let folder_name = bm.folder.trim();
        let parent_id = if folder_name.is_empty() {
            None
        } else {
            let fid = folder_ids
                .entry(folder_name.to_string())
                .or_insert_with(|| {
                    let digest = Sha256::digest(folder_name.as_bytes());
                    let id = format!("bmf-{}", hex_encode(&digest[..8]));
                    let idx_num = folder_child_counts.entry(None).or_insert(0);
                    let frac = format!("{:06}", *idx_num);
                    *idx_num += 1;
                    let ts = HlcTimestamp::new(now_ms, 0, device_id);
                    tree.insert(
                        id.clone(),
                        BookmarkNode {
                            id: id.clone(),
                            parent_id: None,
                            kind: BookmarkNodeKind::Folder,
                            title: folder_name.to_string(),
                            url: None,
                            favicon: None,
                            fractional_index: frac,
                            created_at: bm.created_at,
                            updated_at: ts.clone(),
                            move_ts: ts,
                            deleted: false,
                        },
                    );
                    id
                })
                .clone();
            Some(fid)
        };

        let child_counter = folder_child_counts.entry(parent_id.clone()).or_insert(0);
        let frac = format!("{:06}", *child_counter);
        *child_counter += 1;
        let ts = HlcTimestamp::new(bm.created_at.max(now_ms), 0, device_id);
        tree.insert(
            bm.id.clone(),
            BookmarkNode {
                id: bm.id.clone(),
                parent_id,
                kind: BookmarkNodeKind::Bookmark,
                title: bm.title.clone(),
                url: Some(bm.url.trim().to_string()),
                favicon: sanitize_synced_favicon(&bm.favicon),
                fractional_index: frac,
                created_at: bm.created_at,
                updated_at: ts.clone(),
                move_ts: ts,
                deleted: false,
            },
        );
    }

    tree
}

/// Per-entry encrypted vault record for Sync v2 (replaces monolithic vault blob).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedVaultEntry {
    pub id: String,
    pub encrypted_blob_b64: String,
    pub nonce_b64: String,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Per-entry WebAuthn Passkey record with monotonic `sign_count` anti-clone merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedPasskeyEntry {
    pub credential_id: String,
    pub rp_id: String,
    pub user_id_b64: String,
    pub user_name: String,
    pub encrypted_private_key_b64: String,
    pub nonce_b64: String,
    #[serde(default)]
    pub sign_count: u32,
    #[serde(default)]
    pub transports: Vec<String>,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

impl SyncedPasskeyEntry {
    /// Deterministic CRDT merge preserving the monotonic maximum `sign_count` counter.
    pub fn merge(&self, other: &Self) -> Self {
        let mut winner = if self.updated_at >= other.updated_at {
            self.clone()
        } else {
            other.clone()
        };
        winner.sign_count = self.sign_count.max(other.sign_count);
        winner
    }
}

/// Synced workspace note (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedNote {
    pub id: String,
    pub title: String,
    pub body_markdown: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub created_at: u64,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Synced task item (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedTask {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub completed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub priority: u8,
    #[serde(default)]
    pub created_at: u64,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Synced Space Router rule (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedSpaceRule {
    pub rule: crate::models::SpaceRoutingRule,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Synced browser extension manifest metadata (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedExtensionManifest {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chromium_id: Option<String>,
    pub name: String,
    pub version: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub pinned_to_toolbar: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_url: Option<String>,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Cross-device Send-Tab payload (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendTabPayload {
    pub id: String,
    pub url: String,
    pub title: String,
    pub sender_device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_workspace_id: Option<String>,
    pub sent_at_ms: u64,
}

/// Append-only Tier-2 BYOC delta bundle for Sync v2.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncDeltaV2 {
    pub version: u32,
    pub namespace_id: String,
    pub device_id: String,
    pub seq: u64,
    pub hlc: HlcTimestamp,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmark_nodes: Vec<BookmarkNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vault_entries: Vec<SyncedVaultEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passkeys: Vec<SyncedPasskeyEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<SyncedNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<SyncedTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub space_rules: Vec<SyncedSpaceRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<SyncedExtensionManifest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub send_tabs: Vec<SendTabPayload>,
    /// Optional merged v1 `SyncSnapshot` patch carrying enabled non-bookmark collections
    /// (settings, workspaces, reading list, history, open tabs, encrypted vault envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_patch: Option<super::types::SyncSnapshot>,
}

#[cfg(test)]
fn validate_safe_path_segment(seg: &str, label: &str) -> Result<(), String> {
    let trimmed = seg.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains(['/', '\\', '\0'])
        || trimmed.chars().any(char::is_control)
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("Invalid {label} for BYOC delta path"));
    }
    Ok(())
}

/// Builds the canonical append-only relative object path for a Tier-2 BYOC Sync v2 delta:
/// `namespaces/<namespace_id>/deltas/<device_id>/<seq:012>-<physical_ms:013>-<logical:06>.aetherdelta`.
#[cfg(test)]
pub fn byoc_delta_rel_path(
    namespace_id: &str,
    device_id: &str,
    seq: u64,
    hlc: &HlcTimestamp,
) -> Result<String, String> {
    validate_safe_path_segment(namespace_id, "namespace_id")?;
    validate_safe_path_segment(device_id, "device_id")?;
    Ok(format!(
        "namespaces/{}/deltas/{}/{:012}-{:013}-{:06}.aetherdelta",
        namespace_id.trim(),
        device_id.trim(),
        seq,
        hlc.physical_ms,
        hlc.logical
    ))
}

fn build_delta_v2_aad(delta: &SyncDeltaV2) -> Vec<u8> {
    format!(
        "aether-sync:delta-v2:{}:{}:{}:{}:{}:{}:{}",
        delta.namespace_id.len(),
        delta.namespace_id,
        delta.device_id.len(),
        delta.device_id,
        delta.seq,
        delta.hlc.physical_ms,
        delta.hlc.logical
    )
    .into_bytes()
}

/// Compresses (`zstd`) and AEAD-seals (`AES-256-GCM`) a [`SyncDeltaV2`] into an `AED2` binary frame.
pub fn seal_delta_v2(delta: &SyncDeltaV2, enc_key: &[u8; SYNC_KEY_LEN]) -> Result<Vec<u8>, String> {
    let mut normalized = delta.clone();
    normalized.version = SYNC_DELTA_V2_VERSION;
    normalized
        .send_tabs
        .retain(|st| !st.id.is_empty() && is_safe_synced_url(&st.url, true));
    normalized
        .bookmark_nodes
        .retain(|bn| sanitize_bookmark_node(bn.clone()).is_some());
    let private_ws_ids = normalized
        .snapshot_patch
        .as_ref()
        .map(collect_private_workspace_ids)
        .unwrap_or_default();
    sanitize_delta_v2_fields_with_private_workspaces(
        &mut normalized.notes,
        &mut normalized.tasks,
        &mut normalized.extensions,
        &private_ws_ids,
    );
    if let Some(ref patch) = normalized.snapshot_patch {
        normalized.snapshot_patch = Some(super::sanitize::sanitize_snapshot_for_export(patch));
    }

    let json = Zeroizing::new(
        serde_json::to_vec(&normalized)
            .map_err(|e| format!("Failed to serialize SyncDeltaV2: {e}"))?,
    );
    let compressed = Zeroizing::new(
        zstd::encode_all(json.as_slice(), 3)
            .map_err(|e| format!("Failed to zstd-compress SyncDeltaV2: {e}"))?,
    );

    let aad = build_delta_v2_aad(&normalized);
    let delta_key = derive_sync_format_key(enc_key, b"aether-sync:v2:delta-v2-key");
    let cipher = Aes256Gcm::new_from_slice(&*delta_key)
        .map_err(|e| format!("Failed to init AES-256-GCM for delta v2: {e}"))?;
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
        .map_err(|e| format!("SyncDeltaV2 AEAD encryption failed: {e}"))?;

    let aad_len = u32::try_from(aad.len()).map_err(|_| "SyncDeltaV2 AAD overflow".to_string())?;
    let mut out = Vec::with_capacity(4 + SYNC_NONCE_LEN + 4 + aad.len() + ciphertext.len());
    out.extend_from_slice(SYNC_DELTA_V2_MAGIC);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&aad_len.to_le_bytes());
    out.extend_from_slice(&aad);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Verifies AEAD + AAD, decompresses (`zstd`, bounded), and deserializes an `AED2` [`SyncDeltaV2`] frame.
pub fn unseal_delta_v2(sealed: &[u8], enc_key: &[u8; SYNC_KEY_LEN]) -> Result<SyncDeltaV2, String> {
    let min_header = 4 + SYNC_NONCE_LEN + 4;
    if sealed.len() < min_header || &sealed[..4] != SYNC_DELTA_V2_MAGIC {
        return Err("Invalid SyncDeltaV2 magic or truncated header".to_string());
    }
    let nonce_bytes = &sealed[4..4 + SYNC_NONCE_LEN];
    let aad_len = u32::from_le_bytes([
        sealed[4 + SYNC_NONCE_LEN],
        sealed[4 + SYNC_NONCE_LEN + 1],
        sealed[4 + SYNC_NONCE_LEN + 2],
        sealed[4 + SYNC_NONCE_LEN + 3],
    ]) as usize;
    if aad_len > 4096 || sealed.len() < min_header + aad_len {
        return Err("Invalid SyncDeltaV2 AAD length".to_string());
    }
    let aad = &sealed[min_header..min_header + aad_len];
    let ciphertext = &sealed[min_header + aad_len..];

    let delta_key = derive_sync_format_key(enc_key, b"aether-sync:v2:delta-v2-key");
    let cipher = Aes256Gcm::new_from_slice(&*delta_key)
        .map_err(|e| format!("Failed to init AES-256-GCM for delta v2: {e}"))?;
    let compressed = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(nonce_bytes),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| "SyncDeltaV2 AEAD authentication failed".to_string())?,
    );

    let decoder = zstd::stream::Decoder::new(compressed.as_slice())
        .map_err(|e| format!("Failed to initialize zstd decoder for delta v2: {e}"))?;
    let mut decompressed = Zeroizing::new(Vec::new());
    decoder
        .take((MAX_DECOMPRESSED_DELTA_BYTES + 1) as u64)
        .read_to_end(&mut decompressed)
        .map_err(|e| format!("Failed to zstd-decompress SyncDeltaV2: {e}"))?;
    if decompressed.len() > MAX_DECOMPRESSED_DELTA_BYTES {
        return Err("SyncDeltaV2 decompressed payload exceeds maximum size".to_string());
    }

    let mut delta: SyncDeltaV2 = serde_json::from_slice(&decompressed)
        .map_err(|e| format!("Failed to deserialize SyncDeltaV2: {e}"))?;
    if delta.version != SYNC_DELTA_V2_VERSION {
        return Err(format!(
            "Unsupported SyncDeltaV2 version: {}",
            delta.version
        ));
    }
    let expected_aad = build_delta_v2_aad(&delta);
    if !constant_time_eq(aad, &expected_aad) {
        return Err("SyncDeltaV2 AAD metadata mismatch".to_string());
    }
    delta
        .send_tabs
        .retain(|st| !st.id.is_empty() && is_safe_synced_url(&st.url, true));
    let sanitized_nodes: Vec<BookmarkNode> = delta
        .bookmark_nodes
        .drain(..)
        .filter_map(sanitize_bookmark_node)
        .collect();
    delta.bookmark_nodes = sanitized_nodes;
    let private_ws_ids = delta
        .snapshot_patch
        .as_ref()
        .map(collect_private_workspace_ids)
        .unwrap_or_default();
    sanitize_delta_v2_fields_with_private_workspaces(
        &mut delta.notes,
        &mut delta.tasks,
        &mut delta.extensions,
        &private_ws_ids,
    );
    if let Some(ref patch) = delta.snapshot_patch {
        delta.snapshot_patch = Some(super::sanitize::sanitize_snapshot_on_import(patch));
    }
    Ok(delta)
}

/// Generates a 6-character Crockford Base32 pairing code (`0-9A-HJKMNP-TV-Z`) using `OsRng`.
#[cfg(test)]
pub fn generate_pairing_code() -> String {
    let mut rnd = [0u8; 6];
    OsRng.fill_bytes(&mut rnd);
    let mut out = String::with_capacity(6);
    for b in rnd {
        let idx = (b & 0x1F) as usize;
        out.push(CROCKFORD_BASE32_ALPHABET[idx] as char);
    }
    out
}

/// Validates and canonicalizes a 6-character Crockford Base32 pairing code (ignoring whitespace/`-`).
pub fn validate_pairing_code(raw: &str) -> Result<String, String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.len() != 6 {
        return Err("Pairing code must be exactly 6 Crockford Base32 characters".to_string());
    }
    for b in cleaned.as_bytes() {
        if !CROCKFORD_BASE32_ALPHABET.contains(b) {
            return Err(format!(
                "Invalid Crockford Base32 character '{}' in pairing code",
                *b as char
            ));
        }
    }
    Ok(cleaned)
}
