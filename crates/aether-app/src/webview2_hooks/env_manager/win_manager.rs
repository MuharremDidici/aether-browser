//! Shared Direct/Tunneled WebView2 environment manager and spare-tab pool (`SharedTabEnvManager`).

use super::config::{
    classify_managed_env_exit_without_pid_probe, env_custom_schemes, should_release_managed_env,
    CustomSchemeConfig, ManagedEnvKind, TabEnvConfig, TabWebViewSpec, DEFAULT_ENV_SHUTDOWN_TIMEOUT,
};
use super::profile::{
    build_direct_env_args, build_tunneled_env_args, profile_name_for_tab,
    resolve_shared_tab_storage_layout, SharedTabStorageLayout,
};
use super::win_lifecycle::{create_environment, shutdown_managed_env_and_wait, ManagedEnv};
use super::win_webview::{AetherWebView, ControllerCounterGuard};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2Environment};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

pub(super) struct SpareTabEntry {
    pub(super) webview: AetherWebView,
    pub(super) profile_name: String,
    pub(super) is_private: bool,
    pub(super) use_tunneled_env: bool,
    pub(super) proxy_port: u16,
}

/// Opaque handle to a detached WebView2 environment extracted under lock so callers can
/// pump Win32 messages and wait for clean process exit strictly OUTSIDE `Mutex<SharedTabEnvManager>`.
pub struct EnvShutdownHandle(ManagedEnv);

impl EnvShutdownHandle {
    /// Pumps Win32 messages until this detached environment's browser process exits or `timeout` elapses.
    pub fn wait_and_drop(self, timeout: Duration) -> bool {
        shutdown_managed_env_and_wait(self.0, 0, timeout)
    }
}

/// Waits sequentially for all detached environment handles to exit cleanly within a shared
/// `timeout` budget, strictly outside any `Mutex<SharedTabEnvManager>`.
pub fn wait_for_envs_shutdown(handles: Vec<EnvShutdownHandle>, timeout: Duration) {
    let start = Instant::now();
    for handle in handles {
        let remaining = timeout.saturating_sub(start.elapsed());
        let _ = handle.wait_and_drop(remaining);
    }
}

fn managed_env_has_exited(managed: &ManagedEnv, live_controllers: usize) -> bool {
    let exited_flag = managed.exited.load(Ordering::Acquire);
    let pid = managed.browser_pid.load(Ordering::Acquire);
    if let Some(decided) =
        classify_managed_env_exit_without_pid_probe(exited_flag, pid, live_controllers)
    {
        return decided;
    }
    // SAFETY: Opens a synchronize-only handle to probe whether `pid` has exited, then closes it.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return true;
    };
    // SAFETY: Non-blocking exit check on the handle opened above.
    let done = unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0;
    // SAFETY: Closes the temporary process handle opened above.
    unsafe {
        let _ = CloseHandle(handle);
    }
    done
}

pub(super) struct EnvCreatePlan {
    args: String,
    primary_dir: PathBuf,
    fallback_dir: PathBuf,
    primary_in_use_by_opposite: bool,
    enable_browser_extensions: bool,
    fluent_overlay_scrollbars: bool,
    schemes: Vec<CustomSchemeConfig>,
    shutdown_handles: Vec<EnvShutdownHandle>,
}

pub(super) fn create_env_from_plan(
    plan: EnvCreatePlan,
) -> Result<(PathBuf, ICoreWebView2Environment), String> {
    if !plan.shutdown_handles.is_empty() {
        wait_for_envs_shutdown(plan.shutdown_handles, DEFAULT_ENV_SHUTDOWN_TIMEOUT);
    }
    if !plan.primary_in_use_by_opposite {
        match create_environment(
            &plan.primary_dir,
            plan.args.clone(),
            plan.enable_browser_extensions,
            plan.fluent_overlay_scrollbars,
            &plan.schemes,
        ) {
            Ok(env) => Ok((plan.primary_dir, env)),
            Err(primary_err) if plan.fallback_dir != plan.primary_dir => {
                let env = create_environment(
                    &plan.fallback_dir,
                    plan.args,
                    plan.enable_browser_extensions,
                    plan.fluent_overlay_scrollbars,
                    &plan.schemes,
                )
                .map_err(|fb_err| format!("{primary_err}; fallback failed: {fb_err}"))?;
                Ok((plan.fallback_dir, env))
            }
            Err(err) => Err(err),
        }
    } else {
        let env = create_environment(
            &plan.fallback_dir,
            plan.args,
            plan.enable_browser_extensions,
            plan.fluent_overlay_scrollbars,
            &plan.schemes,
        )?;
        Ok((plan.fallback_dir, env))
    }
}

/// Manages ONE isolated Chrome UI `ICoreWebView2Environment`, ONE shared Direct
/// `ICoreWebView2Environment`, ONE lazy Tunneled `ICoreWebView2Environment`,
/// per-workspace profile isolation, and a single pre-warmed spare tab `AetherWebView`.
pub struct SharedTabEnvManager {
    config: TabEnvConfig,
    pub(super) storage_layout: SharedTabStorageLayout,
    pub(super) chrome_env: Option<ManagedEnv>,
    pub(super) direct_env: Option<ManagedEnv>,
    pub(super) tunneled_env: Option<(u16, ManagedEnv)>,
    pub(super) chrome_env_gen: u64,
    pub(super) direct_env_gen: u64,
    pub(super) tunneled_env_gen: u64,
    pub(super) chrome_in_flight: Arc<AtomicUsize>,
    pub(super) direct_in_flight: Arc<AtomicUsize>,
    pub(super) tunneled_in_flight: Arc<AtomicUsize>,
    pub(super) live_chrome_controllers: Arc<AtomicUsize>,
    pub(super) live_direct_controllers: Arc<AtomicUsize>,
    pub(super) live_tunneled_controllers: Arc<AtomicUsize>,
    pub(super) spare: Option<SpareTabEntry>,
}

impl SharedTabEnvManager {
    pub fn new(config: TabEnvConfig) -> Self {
        let storage_layout = resolve_shared_tab_storage_layout(&config.data_root);
        Self {
            config,
            storage_layout,
            chrome_env: None,
            direct_env: None,
            tunneled_env: None,
            chrome_env_gen: 0,
            direct_env_gen: 0,
            tunneled_env_gen: 0,
            chrome_in_flight: Arc::new(AtomicUsize::new(0)),
            direct_in_flight: Arc::new(AtomicUsize::new(0)),
            tunneled_in_flight: Arc::new(AtomicUsize::new(0)),
            live_chrome_controllers: Arc::new(AtomicUsize::new(0)),
            live_direct_controllers: Arc::new(AtomicUsize::new(0)),
            live_tunneled_controllers: Arc::new(AtomicUsize::new(0)),
            spare: None,
        }
    }

    pub(super) fn env_gen_for(&self, use_tunneled: bool) -> u64 {
        if use_tunneled {
            self.tunneled_env_gen
        } else {
            self.direct_env_gen
        }
    }

    pub(super) fn in_flight_for(&self, use_tunneled: bool) -> Arc<AtomicUsize> {
        if use_tunneled {
            Arc::clone(&self.tunneled_in_flight)
        } else {
            Arc::clone(&self.direct_in_flight)
        }
    }

    fn spare_matches_env(&self, use_tunneled: bool) -> bool {
        self.spare
            .as_ref()
            .is_some_and(|s| s.use_tunneled_env == use_tunneled)
    }

    pub(crate) fn take_spare_webview(&mut self) -> Option<AetherWebView> {
        self.spare.take().map(|entry| entry.webview)
    }

    pub(crate) fn take_spare_for_env(&mut self, use_tunneled: bool) -> Option<AetherWebView> {
        if self.spare_matches_env(use_tunneled) {
            self.spare.take().map(|entry| entry.webview)
        } else {
            None
        }
    }

    #[cfg(test)]
    pub fn storage_layout(&self) -> &SharedTabStorageLayout {
        &self.storage_layout
    }

    pub fn update_config(&mut self, config: TabEnvConfig) {
        if config.data_root != self.config.data_root {
            self.storage_layout = resolve_shared_tab_storage_layout(&config.data_root);
        }
        self.config = config;
    }

    #[cfg(test)]
    pub fn has_chrome_env(&self) -> bool {
        self.chrome_env.is_some()
    }

    #[cfg(test)]
    pub fn has_direct_env(&self) -> bool {
        self.direct_env.is_some()
    }

    #[cfg(test)]
    pub fn has_tunneled_env(&self) -> bool {
        self.tunneled_env.is_some()
    }

    pub fn tunneled_proxy_port(&self) -> Option<u16> {
        self.tunneled_env.as_ref().map(|(port, _)| *port)
    }

    #[cfg(test)]
    pub fn live_chrome_controller_count(&self) -> usize {
        self.live_chrome_controllers.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub fn live_direct_controller_count(&self) -> usize {
        self.live_direct_controllers.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub fn live_tunneled_controller_count(&self) -> usize {
        self.live_tunneled_controllers.load(Ordering::Acquire)
    }

    pub fn invalidate_chrome_env(&mut self) {
        self.chrome_env_gen = self.chrome_env_gen.wrapping_add(1);
        self.chrome_env = None;
    }

    pub fn invalidate_chrome_env_if_exited(&mut self) -> bool {
        let live = self.live_chrome_controllers.load(Ordering::Acquire);
        let in_flight = self.chrome_in_flight.load(Ordering::Acquire);
        let exited = in_flight == 0
            && self
                .chrome_env
                .as_ref()
                .is_some_and(|m| managed_env_has_exited(m, live));
        if exited {
            self.invalidate_chrome_env();
        }
        exited
    }

    #[must_use = "drop the returned spare WebView outside the env manager lock"]
    pub fn invalidate_direct_env(&mut self) -> Option<AetherWebView> {
        self.direct_env_gen = self.direct_env_gen.wrapping_add(1);
        let spare = self.take_spare_for_env(false);
        self.direct_env = None;
        spare
    }

    #[must_use = "drop any returned spare WebView outside the env manager lock"]
    pub fn invalidate_direct_env_if_exited(&mut self) -> (bool, Option<AetherWebView>) {
        let live = self.live_direct_controllers.load(Ordering::Acquire);
        let in_flight = self.direct_in_flight.load(Ordering::Acquire);
        let exited = in_flight == 0
            && self
                .direct_env
                .as_ref()
                .is_some_and(|m| managed_env_has_exited(m, live));
        let spare = if exited {
            self.invalidate_direct_env()
        } else {
            None
        };
        (exited, spare)
    }

    #[must_use = "drop the returned spare WebView outside the env manager lock"]
    pub fn invalidate_tunneled_env(&mut self) -> Option<AetherWebView> {
        self.tunneled_env_gen = self.tunneled_env_gen.wrapping_add(1);
        let spare = self.take_spare_for_env(true);
        self.tunneled_env = None;
        spare
    }

    #[must_use = "drop any returned spare WebView outside the env manager lock"]
    pub fn invalidate_tunneled_env_if_exited(&mut self) -> (bool, Option<AetherWebView>) {
        let live = self.live_tunneled_controllers.load(Ordering::Acquire);
        let in_flight = self.tunneled_in_flight.load(Ordering::Acquire);
        let exited = in_flight == 0
            && self
                .tunneled_env
                .as_ref()
                .is_some_and(|(_, m)| managed_env_has_exited(m, live));
        let spare = if exited {
            self.invalidate_tunneled_env()
        } else {
            None
        };
        (exited, spare)
    }

    /// Extracts the isolated Chrome UI environment for lock-free Win32 shutdown pumping
    /// when no Chrome controllers remain live or in flight.
    pub fn take_chrome_env_for_shutdown(&mut self) -> Option<EnvShutdownHandle> {
        let live = self.live_chrome_controllers.load(Ordering::Acquire);
        let in_flight = self.chrome_in_flight.load(Ordering::Acquire);
        if in_flight > 0 || !should_release_managed_env(self.chrome_env.is_some(), live) {
            return None;
        }
        self.chrome_env_gen = self.chrome_env_gen.wrapping_add(1);
        self.chrome_env.take().map(EnvShutdownHandle)
    }

    /// Extracts the Direct environment for lock-free Win32 shutdown pumping when no Direct
    /// controllers remain live or in flight. Callers should call `take_spare_for_env(false)`
    /// and drop the returned spare WebView strictly outside the manager lock first.
    pub fn take_direct_env_for_shutdown(&mut self) -> Option<EnvShutdownHandle> {
        if self.spare.as_ref().is_some_and(|s| !s.use_tunneled_env) {
            return None;
        }
        let live = self.live_direct_controllers.load(Ordering::Acquire);
        let in_flight = self.direct_in_flight.load(Ordering::Acquire);
        if in_flight > 0 || !should_release_managed_env(self.direct_env.is_some(), live) {
            return None;
        }
        self.direct_env_gen = self.direct_env_gen.wrapping_add(1);
        self.direct_env.take().map(EnvShutdownHandle)
    }

    /// Extracts the Tunneled environment for lock-free Win32 shutdown pumping when no Tunneled
    /// controllers remain live or in flight. Callers should call `take_spare_for_env(true)`
    /// and drop the returned spare WebView strictly outside the manager lock first.
    pub fn take_tunneled_env_for_shutdown(&mut self) -> Option<EnvShutdownHandle> {
        if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
            return None;
        }
        let live = self.live_tunneled_controllers.load(Ordering::Acquire);
        let in_flight = self.tunneled_in_flight.load(Ordering::Acquire);
        if in_flight > 0 || !should_release_managed_env(self.tunneled_env.is_some(), live) {
            return None;
        }
        self.tunneled_env_gen = self.tunneled_env_gen.wrapping_add(1);
        self.tunneled_env
            .take()
            .map(|(_, managed)| EnvShutdownHandle(managed))
    }

    /// Extracts any parked spare tab plus all idle managed environments (Direct, Tunneled,
    /// Chrome) so callers can drop both the spare controller and environments strictly outside
    /// `Mutex<SharedTabEnvManager>`.
    pub fn take_all_for_shutdown_with_spare(
        &mut self,
    ) -> (Option<AetherWebView>, Vec<EnvShutdownHandle>) {
        let spare = self.take_spare_webview();
        let mut handles = Vec::with_capacity(3);
        if let Some(h) = self.take_direct_env_for_shutdown() {
            handles.push(h);
        }
        if let Some(h) = self.take_tunneled_env_for_shutdown() {
            handles.push(h);
        }
        if let Some(h) = self.take_chrome_env_for_shutdown() {
            handles.push(h);
        }
        (spare, handles)
    }

    /// Test/non-Windows helper extracting all idle managed environments.
    #[cfg(any(not(target_os = "windows"), test))]
    pub fn take_all_for_shutdown(&mut self) -> Vec<EnvShutdownHandle> {
        let (_spare, handles) = self.take_all_for_shutdown_with_spare();
        handles
    }

    /// Releases the Direct WebView2 environment and, when no controllers remain live on it,
    /// pumps Win32 messages until `msedgewebview2.exe` flushes cookies/storage and exits.
    #[cfg(any(not(target_os = "windows"), test))]
    pub fn shutdown_direct_env_and_wait(&mut self, timeout: Duration) -> bool {
        if self.spare.as_ref().is_some_and(|s| !s.use_tunneled_env) {
            self.spare = None;
        }
        if self.direct_env.is_none() {
            return true;
        }
        match self.take_direct_env_for_shutdown() {
            Some(handle) => handle.wait_and_drop(timeout),
            None => false,
        }
    }

    /// Releases the Tunneled WebView2 environment and, when no controllers remain live on it,
    /// pumps Win32 messages until `msedgewebview2.exe` flushes cookies/storage and exits.
    #[cfg(any(not(target_os = "windows"), test))]
    pub fn shutdown_tunneled_env_and_wait(&mut self, timeout: Duration) -> bool {
        if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
            self.spare = None;
        }
        if self.tunneled_env.is_none() {
            return true;
        }
        match self.take_tunneled_env_for_shutdown() {
            Some(handle) => handle.wait_and_drop(timeout),
            None => false,
        }
    }

    /// Gracefully releases all managed WebView2 environments (spare, direct, tunneled, chrome) and
    /// waits up to `timeout` for their browser processes to flush SQLite cookie/storage WALs
    /// and exit cleanly before `tao` terminates the host process.
    #[cfg(any(not(target_os = "windows"), test))]
    pub fn shutdown_all_and_wait(&mut self, timeout: Duration) {
        let handles = self.take_all_for_shutdown();
        wait_for_envs_shutdown(handles, timeout);
    }

    pub(super) fn prepare_chrome_env_plan(
        &mut self,
    ) -> Result<ICoreWebView2Environment, Box<EnvCreatePlan>> {
        self.invalidate_chrome_env_if_exited();
        if let Some(ref managed) = self.chrome_env {
            return Ok(managed.env.clone());
        }
        let args = build_direct_env_args(
            &self.config.shield_config,
            self.config.hardware_acceleration,
            self.config.external_args.as_deref(),
        );
        let chrome_dir = self.storage_layout.chrome_ui_dir.clone();
        let schemes =
            env_custom_schemes(ManagedEnvKind::Chrome, &self.config.custom_schemes).to_vec();
        Err(Box::new(EnvCreatePlan {
            args,
            primary_dir: chrome_dir.clone(),
            fallback_dir: chrome_dir,
            primary_in_use_by_opposite: false,
            enable_browser_extensions: false,
            fluent_overlay_scrollbars: self.config.fluent_overlay_scrollbars,
            schemes,
            shutdown_handles: Vec::new(),
        }))
    }

    pub(super) fn prepare_direct_env_plan(
        &mut self,
        stale_spares: &mut Vec<AetherWebView>,
    ) -> Result<Result<ICoreWebView2Environment, EnvCreatePlan>, String> {
        let (_, spare) = self.invalidate_direct_env_if_exited();
        if let Some(s) = spare {
            stale_spares.push(s);
        }
        if let Some(ref managed) = self.direct_env {
            return Ok(Ok(managed.env.clone()));
        }
        let (_, spare) = self.invalidate_tunneled_env_if_exited();
        if let Some(s) = spare {
            stale_spares.push(s);
        }
        let mut shutdown_handles = Vec::new();
        if let Some(h) = self.take_tunneled_env_for_shutdown() {
            shutdown_handles.push(h);
        }
        let args = build_direct_env_args(
            &self.config.shield_config,
            self.config.hardware_acceleration,
            self.config.external_args.as_deref(),
        );
        let primary_dir = self.storage_layout.primary_user_data_dir.clone();
        let fallback_dir = self.storage_layout.direct_fallback_dir.clone();
        let primary_in_use_by_opposite = self
            .tunneled_env
            .as_ref()
            .is_some_and(|(_, m)| m.user_data_dir == primary_dir);
        let schemes =
            env_custom_schemes(ManagedEnvKind::Direct, &self.config.custom_schemes).to_vec();
        Ok(Err(EnvCreatePlan {
            args,
            primary_dir,
            fallback_dir,
            primary_in_use_by_opposite,
            enable_browser_extensions: self.config.enable_browser_extensions,
            fluent_overlay_scrollbars: self.config.fluent_overlay_scrollbars,
            schemes,
            shutdown_handles,
        }))
    }

    pub(super) fn prepare_tunneled_env_plan(
        &mut self,
        proxy_port: u16,
        stale_spares: &mut Vec<AetherWebView>,
    ) -> Result<Result<ICoreWebView2Environment, EnvCreatePlan>, String> {
        let (_, spare) = self.invalidate_tunneled_env_if_exited();
        if let Some(s) = spare {
            stale_spares.push(s);
        }
        if let Some((cached_port, ref managed)) = self.tunneled_env {
            if cached_port == proxy_port && proxy_port > 0 {
                return Ok(Ok(managed.env.clone()));
            }
        }
        let (_, spare) = self.invalidate_direct_env_if_exited();
        if let Some(s) = spare {
            stale_spares.push(s);
        }
        let mut shutdown_handles = Vec::new();
        if self.tunneled_env.is_some() {
            if let Some(h) = self.take_tunneled_env_for_shutdown() {
                shutdown_handles.push(h);
            }
        }
        if let Some(h) = self.take_direct_env_for_shutdown() {
            shutdown_handles.push(h);
        }
        let args = build_tunneled_env_args(
            &self.config.shield_config,
            self.config.hardware_acceleration,
            proxy_port,
            self.config.external_args.as_deref(),
        )?;
        let primary_dir = self.storage_layout.primary_user_data_dir.clone();
        let fallback_dir = self.storage_layout.tunneled_fallback_dir.clone();
        let primary_in_use_by_opposite = self
            .direct_env
            .as_ref()
            .is_some_and(|m| m.user_data_dir == primary_dir);
        let schemes =
            env_custom_schemes(ManagedEnvKind::Tunneled, &self.config.custom_schemes).to_vec();
        Ok(Err(EnvCreatePlan {
            args,
            primary_dir,
            fallback_dir,
            primary_in_use_by_opposite,
            enable_browser_extensions: self.config.enable_browser_extensions,
            fluent_overlay_scrollbars: self.config.fluent_overlay_scrollbars,
            schemes,
            shutdown_handles,
        }))
    }

    pub(super) fn note_controller_created_on_env(
        &self,
        use_tunneled: bool,
        webview: &ICoreWebView2,
    ) {
        if use_tunneled {
            if let Some((_, ref managed)) = self.tunneled_env {
                managed.note_controller_created(webview);
            }
        } else if let Some(ref managed) = self.direct_env {
            managed.note_controller_created(webview);
        }
    }

    pub(super) fn acquire_controller_guard(&self, use_tunneled: bool) -> ControllerCounterGuard {
        if use_tunneled {
            ControllerCounterGuard::acquire(&self.live_tunneled_controllers)
        } else {
            ControllerCounterGuard::acquire(&self.live_direct_controllers)
        }
    }

    pub(super) fn take_matching_spare(&mut self, spec: &TabWebViewSpec) -> Option<AetherWebView> {
        let target_profile = profile_name_for_tab(&spec.workspace_id, spec.is_private);
        let spare_matches = self.spare.as_ref().is_some_and(|s| {
            !s.webview.is_closed()
                && s.profile_name == target_profile
                && s.is_private == spec.is_private
                && s.use_tunneled_env == spec.use_tunneled_env
                && (!spec.use_tunneled_env || s.proxy_port == spec.proxy_port)
        });
        if spare_matches {
            self.spare.take().map(|entry| entry.webview)
        } else {
            None
        }
    }
}
