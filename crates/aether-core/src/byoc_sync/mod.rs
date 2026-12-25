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

mod fs_transport;
mod protocol;
mod replica;
mod webdav;

#[cfg(test)]
mod tests;

pub use fs_transport::ByocFsTransport;
pub use protocol::{
    format_byoc_checkpoint_rel_path, format_byoc_delta_rel_path, format_hlc_filename_part,
    seal_checkpoint_v2, unseal_checkpoint_v2, ByocFolderProvider, ByocSyncTransport,
    SyncCheckpointV2, BYOC_CHECKPOINTS_DIR, BYOC_CHECKPOINT_EXT, BYOC_CHECKPOINT_MAGIC,
    BYOC_CHECKPOINT_VERSION, BYOC_DELTAS_DIR, BYOC_DELTA_EXT, BYOC_ROOT_DIR,
};
pub use replica::{
    compact_byoc_checkpoint, sync_byoc_roundtrip, ByocSyncReport, SyncV2ReplicaState,
};
pub(crate) use webdav::redact_proxy_error;
pub use webdav::{extract_webdav_hrefs, ByocWebDavAuth, ByocWebDavTransport};
