//! IPC handlers for the Zero-Knowledge E2EE Sync Engine (`sync:*` channels).

mod byoc;
mod byos;
mod handlers_deferred;
mod handlers_sync;
mod scheduler;

#[cfg(test)]
mod tests;

pub(crate) use scheduler::mark_sync_dirty;
pub(super) use scheduler::wipe_sync_state;
