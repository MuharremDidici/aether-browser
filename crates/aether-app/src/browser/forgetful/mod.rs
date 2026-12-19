//! Forgetful domain normalization, origin-burn planning, and deferred/hibernated
//! workspace partition wipe queuing and disk cleanup.

mod burns;
mod domain;
mod engine;

#[cfg(test)]
mod tests;

pub use burns::{
    consume_partition_wipe, enqueue_pending_origin_burns, partition_profile_dir,
    queue_partition_wipe, safely_remove_unmounted_partition_files, sanitize_partition_dir,
    PendingOriginBurn, PendingPartitionWipe,
};
pub(crate) use domain::{is_url_forgetful, normalize_domain_host, should_persist_origin_zoom};
