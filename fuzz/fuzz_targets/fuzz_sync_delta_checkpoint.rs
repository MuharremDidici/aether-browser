#![no_main]

//! Fuzz target for `aether-core::sync::unseal_delta_v2` and
//! `aether-core::byoc_sync::unseal_checkpoint_v2` binary frame decoders.

use std::collections::{BTreeMap, BTreeSet};

use aether_core::byoc_sync::{
    seal_checkpoint_v2, unseal_checkpoint_v2, SyncCheckpointV2, BYOC_CHECKPOINT_MAGIC,
    BYOC_CHECKPOINT_VERSION,
};
use aether_core::sync::{
    seal_delta_v2, unseal_delta_v2, HlcTimestamp, SyncDeltaV2, SYNC_DELTA_V2_MAGIC,
    SYNC_DELTA_V2_VERSION,
};
use libfuzzer_sys::fuzz_target;

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

fn build_key(data: &[u8]) -> [u8; KEY_LEN] {
    let mut key = [0x5Au8; KEY_LEN];
    let n = data.len().min(KEY_LEN);
    key[..n].copy_from_slice(&data[..n]);
    key
}

fn wrap_frame(magic: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let aad_len = if data.len() >= 4 {
        u32::from_le_bytes([data[0], data[1], data[2], data[3]])
    } else {
        0
    };
    let mut out = Vec::with_capacity(4 + NONCE_LEN + 4 + data.len());
    out.extend_from_slice(magic);
    out.extend_from_slice(&[0x11u8; NONCE_LEN]);
    out.extend_from_slice(&aad_len.to_le_bytes());
    out.extend_from_slice(data);
    out
}

fuzz_target!(|data: &[u8]| {
    let key = build_key(data);

    // 1. Raw arbitrary bytes against both decoders.
    let _ = unseal_delta_v2(data, &key);
    let _ = unseal_checkpoint_v2(data, &key);

    // 2. Magic-prefixed frames to hit nonce/AAD/AEAD bounds checks immediately.
    let delta_frame = wrap_frame(SYNC_DELTA_V2_MAGIC, data);
    let _ = unseal_delta_v2(&delta_frame, &key);
    let ckpt_frame = wrap_frame(BYOC_CHECKPOINT_MAGIC, data);
    let _ = unseal_checkpoint_v2(&ckpt_frame, &key);

    // 3. Single-byte tamper test on valid sealed frames must always fail authentication.
    if !data.is_empty() {
        let hlc = HlcTimestamp::new(1_700_000_000_000, 1, "dev-fuzz");
        let delta = SyncDeltaV2 {
            version: SYNC_DELTA_V2_VERSION,
            namespace_id: "ns-fuzz".to_string(),
            device_id: "dev-fuzz".to_string(),
            seq: 1,
            hlc: hlc.clone(),
            ..SyncDeltaV2::default()
        };
        if let Ok(mut sealed) = seal_delta_v2(&delta, &key) {
            let pos = if data.len() >= 2 {
                usize::from(u16::from_le_bytes([data[0], data[1]]))
            } else {
                usize::from(data[0])
            };
            let idx = pos % sealed.len();
            sealed[idx] ^= data[0].max(1);
            assert!(
                unseal_delta_v2(&sealed, &key).is_err(),
                "tampered AED2 frame must fail unseal_delta_v2"
            );
        }

        let ckpt = SyncCheckpointV2 {
            version: BYOC_CHECKPOINT_VERSION,
            namespace_id: "ns-fuzz".to_string(),
            created_by_device_id: "dev-fuzz".to_string(),
            hlc,
            compacted_deltas: BTreeSet::new(),
            bookmark_nodes: BTreeMap::new(),
            vault_entries: BTreeMap::new(),
            passkeys: BTreeMap::new(),
            notes: BTreeMap::new(),
            tasks: BTreeMap::new(),
            space_rules: BTreeMap::new(),
            extensions: BTreeMap::new(),
            send_tab_inbox: BTreeMap::new(),
            snapshot: None,
        };
        if let Ok(mut sealed) = seal_checkpoint_v2(&ckpt, &key) {
            let pos = if data.len() >= 2 {
                usize::from(u16::from_le_bytes([data[0], data[1]]))
            } else {
                usize::from(data[0])
            };
            let idx = pos % sealed.len();
            sealed[idx] ^= data[0].max(1);
            assert!(
                unseal_checkpoint_v2(&sealed, &key).is_err(),
                "tampered AEC2 frame must fail unseal_checkpoint_v2"
            );
        }
    }
});
