use super::atomic_io::write_string_atomic;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const WRITE_DEBOUNCE: Duration = Duration::from_millis(250);

type WriteJob = Box<dyn FnOnce() -> serde_json::Result<String> + Send>;

enum WriteCmd {
    Enqueue { path: PathBuf, job: WriteJob },
    Flush(Sender<()>),
    Shutdown,
}

pub(crate) struct BackgroundWriter {
    tx: Option<Sender<WriteCmd>>,
    handle: Option<JoinHandle<()>>,
}

impl BackgroundWriter {
    pub(crate) fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<WriteCmd>();
        let handle = thread::Builder::new()
            .name("aether-storage-writer".into())
            .spawn(move || {
                let mut pending: HashMap<PathBuf, WriteJob> = HashMap::new();
                let mut deadline: Option<Instant> = None;

                let flush_all = |pending: &mut HashMap<PathBuf, WriteJob>| {
                    for (path, job) in pending.drain() {
                        match job() {
                            Ok(payload) => {
                                if let Err(err) = write_string_atomic(&path, &payload) {
                                    eprintln!(
                                        "[aether-storage] failed atomic write to {}: {err}",
                                        path.display()
                                    );
                                }
                            }
                            Err(err) => {
                                eprintln!(
                                    "[aether-storage] failed serializing write for {}: {err}",
                                    path.display()
                                );
                            }
                        }
                    }
                };

                loop {
                    let msg = match deadline {
                        Some(dl) => {
                            let wait = dl.saturating_duration_since(Instant::now());
                            match rx.recv_timeout(wait) {
                                Ok(cmd) => Some(cmd),
                                Err(RecvTimeoutError::Timeout) => {
                                    flush_all(&mut pending);
                                    deadline = None;
                                    continue;
                                }
                                Err(RecvTimeoutError::Disconnected) => None,
                            }
                        }
                        None => rx.recv().ok(),
                    };

                    match msg {
                        Some(WriteCmd::Enqueue { path, job }) => {
                            pending.insert(path, job);
                            if deadline.is_none() {
                                deadline = Some(Instant::now() + WRITE_DEBOUNCE);
                            }
                        }
                        Some(WriteCmd::Flush(ack)) => {
                            flush_all(&mut pending);
                            deadline = None;
                            let _ = ack.send(());
                        }
                        Some(WriteCmd::Shutdown) | None => {
                            flush_all(&mut pending);
                            break;
                        }
                    }
                }
            })
            .ok();

        Self {
            tx: Some(tx),
            handle,
        }
    }

    /// Creates a no-op writer that spawns zero threads and performs zero disk writes.
    /// Used when `profile.lock` is held by another live `StorageManager` instance.
    pub(crate) fn disabled() -> Self {
        Self {
            tx: None,
            handle: None,
        }
    }

    fn dispatch(&self, path: PathBuf, job: WriteJob) {
        let Some(ref tx) = self.tx else {
            return;
        };
        if let Err(mpsc::SendError(WriteCmd::Enqueue { path, job })) =
            tx.send(WriteCmd::Enqueue { path, job })
        {
            match job() {
                Ok(payload) => {
                    if let Err(err) = write_string_atomic(&path, &payload) {
                        eprintln!(
                            "[aether-storage] fallback atomic write failed for {}: {err}",
                            path.display()
                        );
                    }
                }
                Err(err) => {
                    eprintln!(
                        "[aether-storage] fallback serialization failed for {}: {err}",
                        path.display()
                    );
                }
            }
        }
    }

    pub(crate) fn schedule<T: Serialize + Clone + Send + 'static>(
        &self,
        path: PathBuf,
        data: &T,
        pretty: bool,
    ) {
        self.schedule_owned(path, data.clone(), pretty);
    }

    pub(crate) fn schedule_arc<T: Serialize + Send + Sync + 'static>(
        &self,
        path: PathBuf,
        data: Arc<T>,
        pretty: bool,
    ) {
        if self.tx.is_none() {
            return;
        }
        let job: WriteJob = Box::new(move || {
            if pretty {
                serde_json::to_string_pretty(&*data)
            } else {
                serde_json::to_string(&*data)
            }
        });
        self.dispatch(path, job);
    }

    pub(crate) fn schedule_owned<T: Serialize + Send + 'static>(
        &self,
        path: PathBuf,
        data: T,
        pretty: bool,
    ) {
        if self.tx.is_none() {
            return;
        }
        let job: WriteJob = Box::new(move || {
            if pretty {
                serde_json::to_string_pretty(&data)
            } else {
                serde_json::to_string(&data)
            }
        });
        self.dispatch(path, job);
    }

    pub(crate) fn flush(&self) {
        let Some(ref tx) = self.tx else {
            return;
        };
        let (ack_tx, ack_rx) = mpsc::channel();
        if tx.send(WriteCmd::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(5));
        }
    }

    #[cfg(test)]
    pub(crate) fn is_enabled(&self) -> bool {
        self.tx.is_some()
    }
}

impl Drop for BackgroundWriter {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(WriteCmd::Shutdown);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
