use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::protocol::{
    format_byoc_checkpoint_rel_path, format_byoc_delta_rel_path, seal_checkpoint_v2,
    unseal_checkpoint_v2, validate_segment, ByocSyncTransport, SyncCheckpointV2,
    BYOC_CHECKPOINT_VERSION,
};
use crate::sync::{
    bookmark_tree_has_cycle, is_safe_synced_url, merge_bookmark_trees, seal_delta_v2,
    unseal_delta_v2, would_bookmark_move_create_cycle, BookmarkNode, BookmarkNodeKind,
    HlcTimestamp, SendTabPayload, SyncDeltaV2, SyncedExtensionManifest, SyncedNote,
    SyncedPasskeyEntry, SyncedSpaceRule, SyncedTask, SyncedVaultEntry, SYNC_KEY_LEN,
};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<crate::sync::SyncSnapshot>,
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
            snapshot: None,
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

    /// Stages a merged v1 `SyncSnapshot` patch for non-bookmark collections if changed.
    pub fn stage_snapshot_patch(
        &mut self,
        incoming: crate::sync::SyncSnapshot,
        now_ms: u64,
    ) -> bool {
        let next_merged = match self.snapshot.as_ref() {
            Some(prev) => crate::sync::merge_snapshots(prev, &incoming),
            None => incoming,
        };
        if self.snapshot.as_ref() == Some(&next_merged) {
            return false;
        }
        self.hlc.tick(now_ms);
        self.snapshot = Some(next_merged.clone());
        self.pending.snapshot_patch = Some(match self.pending.snapshot_patch.as_ref() {
            Some(prev) => crate::sync::merge_snapshots(prev, &next_merged),
            None => next_merged,
        });
        self.has_pending = true;
        true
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

        if let Some(ref patch) = delta.snapshot_patch {
            let next = match self.snapshot.as_ref() {
                Some(prev) => crate::sync::merge_snapshots(prev, patch),
                None => patch.clone(),
            };
            self.snapshot = Some(next);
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
            snapshot: self.snapshot.clone(),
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
        if let Some(ref snap) = ckpt.snapshot {
            let next = match self.snapshot.as_ref() {
                Some(prev) => crate::sync::merge_snapshots(prev, snap),
                None => snap.clone(),
            };
            self.snapshot = Some(next);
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
    for ckpt_path in ckpts {
        if state.applied_delta_paths.contains(&ckpt_path) {
            continue;
        }
        let raw = transport.get_checkpoint_bytes(&ckpt_path)?;
        let ckpt = unseal_checkpoint_v2(&raw, enc_key)?;
        state.apply_checkpoint(&ckpt, now_ms)?;
        state.applied_delta_paths.insert(ckpt_path.clone());
        report.checkpoint_applied = Some(ckpt_path);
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
