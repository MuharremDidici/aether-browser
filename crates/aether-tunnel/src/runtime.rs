use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use tokio::sync::watch;

use crate::proxy::{bind_std_loopback_listener, spawn_listener_accept_loop, ProxySharedState};

pub(crate) struct TunnelRuntimeSlot {
    pub(crate) runtime: Mutex<Option<tokio::runtime::Runtime>>,
    pub(crate) rt_handle: OnceLock<tokio::runtime::Handle>,
    pub(crate) pending_listener: Mutex<Option<std::net::TcpListener>>,
    pub(crate) preferred_port: Option<u16>,
    pub(crate) proxy_port: Arc<AtomicU16>,
    pub(crate) lazy_dormant: AtomicBool,
    pub(crate) boot_lock: Mutex<()>,
    pub(crate) state: Arc<ProxySharedState>,
    pub(crate) shutdown_tx: watch::Sender<bool>,
    pub(crate) shutdown_called: Arc<AtomicBool>,
    pub(crate) last_error: Arc<RwLock<Option<String>>>,
}

impl TunnelRuntimeSlot {
    /// Lazily binds the loopback listener (if not yet bound) and builds the 4-worker Tokio runtime.
    pub(crate) fn ensure_runtime_handle(&self) -> Result<tokio::runtime::Handle, String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }
        if let Some(handle) = self.rt_handle.get() {
            return Ok(handle.clone());
        }
        let _boot_guard = self.boot_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }
        if let Some(handle) = self.rt_handle.get() {
            return Ok(handle.clone());
        }

        let std_listener = {
            let mut guard = self
                .pending_listener
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match guard.take() {
                Some(l) => l,
                None => {
                    let (listener, bound_port) = bind_std_loopback_listener(self.preferred_port)?;
                    self.proxy_port.store(bound_port, Ordering::Release);
                    self.state
                        .local_proxy_port
                        .store(bound_port, Ordering::Release);
                    self.state.add_bound_proxy_port(bound_port);
                    listener
                }
            }
        };

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("aether-tunnel")
            .enable_all()
            .build()
            .map_err(|e| format!("failed to build tunnel async runtime: {e}"))?;

        let handle = runtime.handle().clone();
        {
            let _enter = handle.enter();
            match tokio::net::TcpListener::from_std(std_listener) {
                Ok(listener) => {
                    spawn_listener_accept_loop(
                        listener,
                        Arc::clone(&self.state),
                        self.shutdown_tx.subscribe(),
                    );
                }
                Err(err) => {
                    if let Ok(mut e) = self.last_error.write() {
                        *e = Some(format!("failed to adopt loopback proxy listener: {err}"));
                    }
                }
            }
        }

        let _ = self.rt_handle.set(handle.clone());
        self.lazy_dormant.store(false, Ordering::Release);
        *self.runtime.lock().unwrap_or_else(|e| e.into_inner()) = Some(runtime);
        Ok(handle)
    }

    pub(crate) fn shutdown(&self) {
        let _boot_guard = self.boot_lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self
            .pending_listener
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(rt) = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            rt.shutdown_timeout(Duration::from_millis(300));
        }
    }
}
