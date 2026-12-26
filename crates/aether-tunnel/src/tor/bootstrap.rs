use std::sync::atomic::Ordering;
use std::sync::Arc;

use futures::StreamExt;
use tokio::sync::watch;

use super::{create_unbootstrapped_client_for, TorEngine};

impl TorEngine {
    /// Lazily initializes and bootstraps Arti on the provided Tokio runtime handle.
    /// - If already bootstrapped (e.g. waking from standby), restores `"Tor connected"` immediately.
    /// - If recovering from an earlier bootstrap error, drops any broken unready client first.
    /// - Safe to call multiple times; avoids starting duplicate bootstrap tasks.
    pub fn ensure_bootstrap(
        self: &Arc<Self>,
        handle: &tokio::runtime::Handle,
        on_change: Arc<dyn Fn() + Send + Sync>,
    ) {
        if self.shutdown_flag.load(Ordering::Acquire) {
            return;
        }
        if self.ready.load(Ordering::Acquire) {
            self.bootstrap_percent.store(100, Ordering::Release);
            if let Ok(mut err) = self.last_error.write() {
                *err = None;
            }
            if let Ok(mut txt) = self.status_text.write() {
                *txt = "Tor connected".into();
            }
            on_change();
            return;
        }
        if self.bootstrapping.swap(true, Ordering::AcqRel) {
            return;
        }

        // If a previous attempt ended in error while unready, discard the failed client instance
        // so Arti starts with a clean handle.
        let had_error = self
            .last_error
            .read()
            .ok()
            .and_then(|e| e.clone())
            .is_some();
        if had_error {
            if let Ok(mut guard) = self.client.write() {
                *guard = None;
            }
            self.bootstrap_percent.store(0, Ordering::Release);
        }

        let gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut err) = self.last_error.write() {
            *err = None;
        }
        if let Ok(mut txt) = self.status_text.write() {
            *txt = "Starting embedded Tor client...".into();
        }
        on_change();

        let engine = Arc::clone(self);
        handle.spawn(async move {
            let _boot_guard = BootstrappingGuard {
                engine: Arc::clone(&engine),
                gen,
            };
            engine.run_bootstrap(gen, on_change).await;
        });
    }

    async fn run_bootstrap(&self, gen: u64, on_change: Arc<dyn Fn() + Send + Sync>) {
        if self.is_stale_or_shutdown(gen) {
            return;
        }

        let existing_client = self.client.read().ok().and_then(|g| g.clone());
        let client = match existing_client {
            Some(c) => c,
            None => {
                let data_dir = self.data_dir.clone();
                let bridge_lines = self.bridges();
                let init_res = tokio::task::spawn_blocking(move || {
                    create_unbootstrapped_client_for(&data_dir, &bridge_lines)
                })
                .await
                .map_err(|e| format!("Tor initialization task panicked: {e}"))
                .and_then(|r| r);
                match init_res {
                    Ok((arc_c, pinned_handles)) => {
                        if self.is_stale_or_shutdown(gen) {
                            return;
                        }
                        if let Ok(mut handles) = self.pinned_pt_handles.lock() {
                            *handles = pinned_handles;
                        }
                        if let Ok(mut guard) = self.client.write() {
                            if self.is_stale_or_shutdown(gen) {
                                return;
                            }
                            *guard = Some(Arc::clone(&arc_c));
                        }
                        arc_c
                    }
                    Err(err_msg) => {
                        self.record_error(gen, err_msg, &on_change);
                        return;
                    }
                }
            }
        };

        let mut events = client.bootstrap_events();
        let mut events_done = false;
        let client_for_boot = Arc::clone(&client);
        let bootstrap_fut = tokio::spawn(async move { client_for_boot.bootstrap().await });
        if let Ok(mut guard) = self.bootstrap_abort.lock() {
            *guard = Some((gen, bootstrap_fut.abort_handle()));
        }
        let mut cancel_rx = self.cancel_tx.subscribe();

        // Drain bootstrap status updates while bootstrap runs
        tokio::pin!(bootstrap_fut);
        let boot_result: Option<Result<(), String>>;

        loop {
            if self.is_stale_or_shutdown(gen) {
                bootstrap_fut.abort();
                self.clear_bootstrap_abort(gen);
                if self.shutdown_flag.load(Ordering::Acquire) {
                    self.bootstrapping.store(false, Ordering::Release);
                }
                return;
            }

            tokio::select! {
                res = &mut bootstrap_fut => {
                    self.clear_bootstrap_abort(gen);
                    boot_result = Some(match res {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(e)) => Err(format!("Tor bootstrap failed: {e}")),
                        Err(e) => Err(format!("Tor bootstrap task failed: {e}")),
                    });
                    break;
                }
                _ = wait_for_generation_cancel(&mut cancel_rx, gen) => {
                    bootstrap_fut.abort();
                    self.clear_bootstrap_abort(gen);
                    if self.shutdown_flag.load(Ordering::Acquire) {
                        self.bootstrapping.store(false, Ordering::Release);
                    }
                    return;
                }
                maybe_status = events.next(), if !events_done => {
                    match maybe_status {
                        Some(bs) => {
                            let raw_pct = (bs.as_frac().clamp(0.0, 1.0) * 100.0).round() as u8;
                            let pct = if bs.ready_for_traffic() { 100 } else { raw_pct.min(99) };
                            self.bootstrap_percent.store(pct, Ordering::Release);

                            if bs.ready_for_traffic() {
                                self.ready.store(true, Ordering::Release);
                                if let Ok(mut txt) = self.status_text.write() {
                                    *txt = "Tor connected".into();
                                }
                            } else if let Some(blockage) = bs.blocked() {
                                if let Ok(mut txt) = self.status_text.write() {
                                    *txt = format!("Connecting to Tor ({}%): {}", pct, blockage.kind());
                                }
                            } else if let Ok(mut txt) = self.status_text.write() {
                                let detail = bs.to_string();
                                let clean_detail = detail.trim();
                                if clean_detail.is_empty() {
                                    *txt = format!("Bootstrapping Tor ({pct}%)");
                                } else {
                                    *txt = format!("Bootstrapping Tor ({pct}%): {clean_detail}");
                                }
                            }
                            on_change();
                        }
                        None => {
                            events_done = true;
                        }
                    }
                }
            }
        }

        if self.is_stale_or_shutdown(gen) {
            return;
        }

        match boot_result {
            Some(Ok(())) => {
                self.bootstrap_percent.store(100, Ordering::Release);
                self.ready.store(true, Ordering::Release);
                self.bootstrapping.store(false, Ordering::Release);
                if let Ok(mut err) = self.last_error.write() {
                    *err = None;
                }
                if let Ok(mut txt) = self.status_text.write() {
                    *txt = "Tor connected".into();
                }
                on_change();
            }
            Some(Err(err_msg)) => {
                self.record_error(gen, err_msg, &on_change);
            }
            None => {
                self.bootstrapping.store(false, Ordering::Release);
            }
        }
    }

    fn record_error(&self, gen: u64, err_msg: String, on_change: &Arc<dyn Fn() + Send + Sync>) {
        if self.is_stale_or_shutdown(gen) {
            return;
        }
        self.ready.store(false, Ordering::Release);
        self.bootstrapping.store(false, Ordering::Release);
        if let Ok(mut err) = self.last_error.write() {
            *err = Some(err_msg);
        }
        if let Ok(mut txt) = self.status_text.write() {
            *txt = "Tor connection error".into();
        }
        on_change();
    }

    fn is_stale_or_shutdown(&self, gen: u64) -> bool {
        self.shutdown_flag.load(Ordering::Acquire) || self.generation.load(Ordering::Acquire) != gen
    }
}

pub(super) struct BootstrappingGuard {
    pub(super) engine: Arc<TorEngine>,
    pub(super) gen: u64,
}

impl Drop for BootstrappingGuard {
    fn drop(&mut self) {
        if self.engine.shutdown_flag.load(Ordering::Acquire)
            || self.engine.generation.load(Ordering::Acquire) == self.gen
        {
            self.engine.bootstrapping.store(false, Ordering::Release);
        }
    }
}

async fn wait_for_generation_cancel(rx: &mut watch::Receiver<u64>, current_gen: u64) {
    while *rx.borrow() <= current_gen {
        if rx.changed().await.is_err() {
            break;
        }
    }
}
