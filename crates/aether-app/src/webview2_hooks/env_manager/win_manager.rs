//! Shared Direct/Tunneled WebView2 environment manager and spare-tab pool (`SharedTabEnvManager`).

use super::config::{
    classify_managed_env_exit_without_pid_probe, env_custom_schemes, should_release_managed_env,
    should_retry_stale_cached_env, ChromeWebViewSpec, CustomSchemeConfig, ManagedEnvKind,
    TabEnvConfig, TabWebViewSpec, CHROME_PROFILE_NAME, DEFAULT_ENV_SHUTDOWN_TIMEOUT,
};
use super::profile::{
    build_direct_env_args, build_tunneled_env_args, controller_profile_name_for_options,
    profile_name_for_tab, resolve_shared_tab_storage_layout, SharedTabStorageLayout,
};
use super::win_chrome::{create_controller_for_profile_strict, finalize_chrome_webview};
use super::win_lifecycle::{create_environment, shutdown_managed_env_and_wait, ManagedEnv};
use super::win_tab::{create_controller_for_profile, finalize_tab_webview};
use super::win_webview::{create_tab_container_hwnd, AetherWebView, ControllerCounterGuard};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2Environment};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

struct SpareTabEntry {
    webview: AetherWebView,
    profile_name: String,
    is_private: bool,
    use_tunneled_env: bool,
    proxy_port: u16,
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

struct EnvCreatePlan {
    args: String,
    primary_dir: PathBuf,
    fallback_dir: PathBuf,
    primary_in_use_by_opposite: bool,
    enable_browser_extensions: bool,
    fluent_overlay_scrollbars: bool,
    schemes: Vec<CustomSchemeConfig>,
    shutdown_handles: Vec<EnvShutdownHandle>,
}

fn create_env_from_plan(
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
    storage_layout: SharedTabStorageLayout,
    chrome_env: Option<ManagedEnv>,
    direct_env: Option<ManagedEnv>,
    tunneled_env: Option<(u16, ManagedEnv)>,
    chrome_env_gen: u64,
    direct_env_gen: u64,
    tunneled_env_gen: u64,
    chrome_in_flight: Arc<AtomicUsize>,
    direct_in_flight: Arc<AtomicUsize>,
    tunneled_in_flight: Arc<AtomicUsize>,
    live_chrome_controllers: Arc<AtomicUsize>,
    live_direct_controllers: Arc<AtomicUsize>,
    live_tunneled_controllers: Arc<AtomicUsize>,
    spare: Option<SpareTabEntry>,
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

    fn env_gen_for(&self, use_tunneled: bool) -> u64 {
        if use_tunneled {
            self.tunneled_env_gen
        } else {
            self.direct_env_gen
        }
    }

    fn in_flight_for(&self, use_tunneled: bool) -> Arc<AtomicUsize> {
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

    fn prepare_chrome_env_plan(&mut self) -> Result<ICoreWebView2Environment, Box<EnvCreatePlan>> {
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

    /// Lazily initializes and returns the isolated Chrome UI WebView2 environment.
    /// Runs in `chrome_ui_dir` (`<data_root>/chrome-ui`) and exclusively registers
    /// `aether-chrome://` custom schemes so privileged UI never shares a browser process
    /// or locks `primary_user_data_dir` across Direct <-> Tunneled tab migrations.
    #[cfg(test)]
    pub fn ensure_chrome_env(&mut self) -> Result<ICoreWebView2Environment, String> {
        match self.prepare_chrome_env_plan() {
            Ok(env) => Ok(env),
            Err(plan) => {
                let (chrome_dir, env) = create_env_from_plan(*plan)?;
                self.chrome_env = Some(ManagedEnv::new(env.clone(), chrome_dir));
                Ok(env)
            }
        }
    }

    fn prepare_direct_env_plan(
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

    fn prepare_tunneled_env_plan(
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

    /// Lazily initializes and returns the single shared Direct WebView2 environment.
    #[cfg(test)]
    pub fn ensure_direct_env(&mut self) -> Result<ICoreWebView2Environment, String> {
        let mut stale_spares = Vec::new();
        let res = self.prepare_direct_env_plan(&mut stale_spares);
        drop(stale_spares);
        match res? {
            Ok(env) => Ok(env),
            Err(plan) => {
                let (chosen_dir, env) = create_env_from_plan(plan)?;
                self.direct_env = Some(ManagedEnv::new(env.clone(), chosen_dir));
                Ok(env)
            }
        }
    }

    /// Lazily initializes and returns the shared Tunneled WebView2 environment for `proxy_port`.
    /// Never created until explicitly requested with `proxy_port > 0`.
    ///
    /// Reuses the same `primary_user_data_dir` as Direct mode once the Direct environment has
    /// exited cleanly so toggling Fast-DPI/DoH/Proxy or restarting with `autoConnectOnStart: false`
    /// never logs the user out. If another window still holds the primary UDF open, falls back
    /// to a deterministic port-free `tunneled` directory (never `tunneled-{proxy_port}`).
    #[cfg(test)]
    pub fn ensure_tunneled_env(
        &mut self,
        proxy_port: u16,
    ) -> Result<ICoreWebView2Environment, String> {
        let mut stale_spares = Vec::new();
        let res = self.prepare_tunneled_env_plan(proxy_port, &mut stale_spares);
        drop(stale_spares);
        match res? {
            Ok(env) => Ok(env),
            Err(plan) => {
                let (chosen_dir, env) = create_env_from_plan(plan)?;
                self.tunneled_env = Some((proxy_port, ManagedEnv::new(env.clone(), chosen_dir)));
                Ok(env)
            }
        }
    }

    #[cfg(test)]
    fn ensure_env_for(
        &mut self,
        use_tunneled: bool,
        proxy_port: u16,
    ) -> Result<ICoreWebView2Environment, String> {
        if use_tunneled {
            self.ensure_tunneled_env(proxy_port)
        } else {
            self.ensure_direct_env()
        }
    }

    fn note_controller_created_on_env(&self, use_tunneled: bool, webview: &ICoreWebView2) {
        if use_tunneled {
            if let Some((_, ref managed)) = self.tunneled_env {
                managed.note_controller_created(webview);
            }
        } else if let Some(ref managed) = self.direct_env {
            managed.note_controller_created(webview);
        }
    }

    fn acquire_controller_guard(&self, use_tunneled: bool) -> ControllerCounterGuard {
        if use_tunneled {
            ControllerCounterGuard::acquire(&self.live_tunneled_controllers)
        } else {
            ControllerCounterGuard::acquire(&self.live_direct_controllers)
        }
    }

    fn take_matching_spare(&mut self, spec: &TabWebViewSpec) -> Option<AetherWebView> {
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

    /// Creates a fresh [`AetherWebView`] inside `parent_hwnd` using the shared Direct or
    /// lazy Tunneled WebView2 environment and workspace/private profile options.
    #[cfg(test)]
    pub fn create_tab_webview(
        &mut self,
        parent_hwnd: HWND,
        spec: TabWebViewSpec,
    ) -> Result<AetherWebView, String> {
        let profile_name = profile_name_for_tab(&spec.workspace_id, spec.is_private);
        let opt_profile_name = controller_profile_name_for_options(
            &profile_name,
            spec.is_private,
            self.storage_layout.default_ws_uses_default_profile,
        );
        let env = self.ensure_env_for(spec.use_tunneled_env, spec.proxy_port)?;
        let hwnd = create_tab_container_hwnd(parent_hwnd, spec.bounds, spec.visible, false)?;
        let controller =
            match create_controller_for_profile(hwnd, &env, opt_profile_name, spec.is_private) {
                Ok(c) => c,
                Err(e) => {
                    // SAFETY: Cleans up the unattached container HWND created on the UI thread above.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return Err(e);
                }
            };
        // SAFETY: Queries the `ICoreWebView2` belonging to `controller` on the UI STA thread.
        let webview = match unsafe { controller.CoreWebView2() } {
            Ok(core) => core,
            Err(e) => {
                // SAFETY: Closes failed controller and destroys container HWND on the UI STA thread.
                unsafe {
                    let _ = controller.Close();
                    let _ = DestroyWindow(hwnd);
                }
                return Err(format!("Controller::CoreWebView2 failed: {e}"));
            }
        };

        self.note_controller_created_on_env(spec.use_tunneled_env, &webview);
        let controller_guard = self.acquire_controller_guard(spec.use_tunneled_env);

        let awv = AetherWebView {
            id: spec.tab_id.clone(),
            parent: Cell::new(parent_hwnd),
            hwnd,
            controller,
            webview,
            env,
            profile_name,
            is_private: spec.is_private,
            is_tunneled: spec.use_tunneled_env,
            closed: Cell::new(false),
            controller_guard,
        };

        finalize_tab_webview(&awv, &spec)?;
        Ok(awv)
    }

    /// Creates the privileged Chrome UI [`AetherWebView`] inside the isolated `chrome_env`
    /// using strict `ICoreWebView2Environment10` profile isolation (`SetProfileName("aether-chrome")`,
    /// never falling back to default profile and never prefixed with `"ws-"`).
    #[cfg(test)]
    pub fn create_chrome_webview(
        &mut self,
        parent_hwnd: HWND,
        spec: ChromeWebViewSpec,
    ) -> Result<AetherWebView, String> {
        self.invalidate_chrome_env_if_exited();
        let reused_cached_env = self.chrome_env.is_some();
        let mut env = self.ensure_chrome_env()?;
        let hwnd =
            create_tab_container_hwnd(parent_hwnd, spec.bounds, spec.visible, spec.z_order_bottom)?;
        let controller =
            match create_controller_for_profile_strict(hwnd, &env, CHROME_PROFILE_NAME, false) {
                Ok(c) => c,
                Err(first_err) => {
                    let live = self.live_chrome_controllers.load(Ordering::Acquire);
                    if should_retry_stale_cached_env(reused_cached_env, live) {
                        // Cached chrome_env had zero live controllers and likely exited right
                        // before controller creation; recreate once on a fresh environment.
                        self.invalidate_chrome_env();
                        match self.ensure_chrome_env().and_then(|fresh_env| {
                            env = fresh_env;
                            create_controller_for_profile_strict(
                                hwnd,
                                &env,
                                CHROME_PROFILE_NAME,
                                false,
                            )
                        }) {
                            Ok(c) => c,
                            Err(retry_err) => {
                                // SAFETY: Cleans up the unattached Chrome container HWND on the UI thread.
                                unsafe {
                                    let _ = DestroyWindow(hwnd);
                                }
                                if self.live_chrome_controllers.load(Ordering::Acquire) == 0 {
                                    self.invalidate_chrome_env();
                                }
                                return Err(retry_err);
                            }
                        }
                    } else {
                        // SAFETY: Cleans up the unattached Chrome container HWND on the UI thread.
                        unsafe {
                            let _ = DestroyWindow(hwnd);
                        }
                        if live == 0 {
                            self.invalidate_chrome_env();
                        }
                        return Err(first_err);
                    }
                }
            };
        // SAFETY: Queries the `ICoreWebView2` belonging to `controller` on the UI STA thread.
        let webview = match unsafe { controller.CoreWebView2() } {
            Ok(core) => core,
            Err(e) => {
                // SAFETY: Closes failed Chrome controller and destroys its container HWND.
                unsafe {
                    let _ = controller.Close();
                    let _ = DestroyWindow(hwnd);
                }
                if self.live_chrome_controllers.load(Ordering::Acquire) == 0 {
                    self.invalidate_chrome_env();
                }
                return Err(format!("Controller::CoreWebView2 failed: {e}"));
            }
        };

        if let Some(ref managed) = self.chrome_env {
            managed.note_controller_created(&webview);
        }
        let controller_guard = ControllerCounterGuard::acquire(&self.live_chrome_controllers);

        let awv = AetherWebView {
            id: "aether-chrome".to_string(),
            parent: Cell::new(parent_hwnd),
            hwnd,
            controller,
            webview,
            env,
            profile_name: CHROME_PROFILE_NAME.to_string(),
            is_private: false,
            is_tunneled: false,
            closed: Cell::new(false),
            controller_guard,
        };

        finalize_chrome_webview(&awv, &spec)?;
        Ok(awv)
    }
}

struct InFlightEnvGuard(Arc<AtomicUsize>);

impl InFlightEnvGuard {
    fn acquire(counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }
}

impl Drop for InFlightEnvGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn ensure_chrome_env_unlocked(
    env_mgr: &Mutex<SharedTabEnvManager>,
) -> Result<(ICoreWebView2Environment, bool, u64, InFlightEnvGuard), String> {
    let (plan, start_gen, in_flight) = {
        let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        let guard = InFlightEnvGuard::acquire(Arc::clone(&mgr.chrome_in_flight));
        let start_gen = mgr.chrome_env_gen;
        match mgr.prepare_chrome_env_plan() {
            Ok(env) => return Ok((env, true, start_gen, guard)),
            Err(plan) => (plan, start_gen, guard),
        }
    };
    let (chosen_dir, created_env) = create_env_from_plan(*plan)?;
    let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
    if mgr.chrome_env_gen != start_gen {
        return Err("Chrome WebView2 environment invalidated during creation".to_string());
    }
    if let Some(ref existing) = mgr.chrome_env {
        return Ok((existing.env.clone(), true, mgr.chrome_env_gen, in_flight));
    }
    mgr.chrome_env = Some(ManagedEnv::new(created_env.clone(), chosen_dir));
    Ok((created_env, false, mgr.chrome_env_gen, in_flight))
}

fn live_chrome_controller_count(env_mgr: &Mutex<SharedTabEnvManager>) -> usize {
    let mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
    mgr.live_chrome_controllers.load(Ordering::Acquire)
}

fn invalidate_chrome_env_if_idle(env_mgr: &Mutex<SharedTabEnvManager>) {
    let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
    if mgr.live_chrome_controllers.load(Ordering::Acquire) == 0
        && mgr.chrome_in_flight.load(Ordering::Acquire) == 0
    {
        mgr.invalidate_chrome_env();
    }
}

/// Creates the privileged Chrome UI [`AetherWebView`] inside the isolated `chrome_env`
/// without ever holding the `Mutex<SharedTabEnvManager>` lock across Win32 message pumps
/// (`create_environment` or `create_controller_for_profile_strict`).
pub fn create_chrome_webview_unlocked(
    env_mgr: &Mutex<SharedTabEnvManager>,
    parent_hwnd: HWND,
    spec: ChromeWebViewSpec,
) -> Result<AetherWebView, String> {
    let (mut env, reused_cached_env, mut env_gen, _in_flight) =
        ensure_chrome_env_unlocked(env_mgr)?;
    let mut _in_flight_guard = Some(_in_flight);
    let hwnd =
        create_tab_container_hwnd(parent_hwnd, spec.bounds, spec.visible, spec.z_order_bottom)?;
    let controller =
        match create_controller_for_profile_strict(hwnd, &env, CHROME_PROFILE_NAME, false) {
            Ok(c) => c,
            Err(first_err) => {
                let live = live_chrome_controller_count(env_mgr);
                if should_retry_stale_cached_env(reused_cached_env, live) {
                    _in_flight_guard = None;
                    invalidate_chrome_env_if_idle(env_mgr);
                    match ensure_chrome_env_unlocked(env_mgr).and_then(
                        |(fresh_env, _, fresh_gen, fresh_guard)| {
                            env = fresh_env;
                            env_gen = fresh_gen;
                            _in_flight_guard = Some(fresh_guard);
                            create_controller_for_profile_strict(
                                hwnd,
                                &env,
                                CHROME_PROFILE_NAME,
                                false,
                            )
                        },
                    ) {
                        Ok(c) => c,
                        Err(retry_err) => {
                            _in_flight_guard = None;
                            // SAFETY: Cleans up the unattached Chrome container HWND on the UI thread.
                            unsafe {
                                let _ = DestroyWindow(hwnd);
                            }
                            invalidate_chrome_env_if_idle(env_mgr);
                            return Err(retry_err);
                        }
                    }
                } else {
                    _in_flight_guard = None;
                    // SAFETY: Cleans up the unattached Chrome container HWND on the UI thread.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    invalidate_chrome_env_if_idle(env_mgr);
                    return Err(first_err);
                }
            }
        };
    // SAFETY: Queries the `ICoreWebView2` belonging to `controller` on the UI STA thread.
    let webview = match unsafe { controller.CoreWebView2() } {
        Ok(core) => core,
        Err(e) => {
            _in_flight_guard = None;
            // SAFETY: Closes failed Chrome controller and destroys its container HWND.
            unsafe {
                let _ = controller.Close();
                let _ = DestroyWindow(hwnd);
            }
            invalidate_chrome_env_if_idle(env_mgr);
            return Err(format!("Controller::CoreWebView2 failed: {e}"));
        }
    };

    let controller_guard = {
        let mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        if mgr.chrome_env_gen != env_gen {
            drop(mgr);
            _in_flight_guard = None;
            // SAFETY: Closes stale controller created before environment invalidation.
            unsafe {
                let _ = controller.Close();
                let _ = DestroyWindow(hwnd);
            }
            return Err(
                "Chrome WebView2 environment invalidated during controller setup".to_string(),
            );
        }
        if let Some(ref managed) = mgr.chrome_env {
            managed.note_controller_created(&webview);
        }
        ControllerCounterGuard::acquire(&mgr.live_chrome_controllers)
    };
    drop(_in_flight_guard);

    let awv = AetherWebView {
        id: "aether-chrome".to_string(),
        parent: Cell::new(parent_hwnd),
        hwnd,
        controller,
        webview,
        env,
        profile_name: CHROME_PROFILE_NAME.to_string(),
        is_private: false,
        is_tunneled: false,
        closed: Cell::new(false),
        controller_guard,
    };

    finalize_chrome_webview(&awv, &spec)?;
    Ok(awv)
}

fn ensure_tab_env_unlocked(
    env_mgr: &Mutex<SharedTabEnvManager>,
    use_tunneled: bool,
    proxy_port: u16,
) -> Result<(ICoreWebView2Environment, bool, u64, InFlightEnvGuard), String> {
    let (plan_res, start_gen, in_flight, stale_spares) = {
        let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        let guard = InFlightEnvGuard::acquire(mgr.in_flight_for(use_tunneled));
        let start_gen = mgr.env_gen_for(use_tunneled);
        let mut stale_spares = Vec::new();
        let prepared = if use_tunneled {
            mgr.prepare_tunneled_env_plan(proxy_port, &mut stale_spares)
        } else {
            mgr.prepare_direct_env_plan(&mut stale_spares)
        };
        (prepared, start_gen, guard, stale_spares)
    };
    drop(stale_spares);
    let plan = match plan_res? {
        Ok(env) => return Ok((env, true, start_gen, in_flight)),
        Err(plan) => plan,
    };
    let (chosen_dir, created_env) = create_env_from_plan(plan)?;
    let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
    if mgr.env_gen_for(use_tunneled) != start_gen {
        return Err("Tab WebView2 environment invalidated during creation".to_string());
    }
    if use_tunneled {
        if let Some((cached_port, ref existing)) = mgr.tunneled_env {
            if cached_port == proxy_port && proxy_port > 0 {
                return Ok((existing.env.clone(), true, mgr.tunneled_env_gen, in_flight));
            }
            return Err("Tunneled WebView2 proxy port changed during creation".to_string());
        }
        mgr.tunneled_env = Some((proxy_port, ManagedEnv::new(created_env.clone(), chosen_dir)));
    } else {
        if let Some(ref existing) = mgr.direct_env {
            return Ok((existing.env.clone(), true, mgr.direct_env_gen, in_flight));
        }
        mgr.direct_env = Some(ManagedEnv::new(created_env.clone(), chosen_dir));
    }
    Ok((created_env, false, mgr.env_gen_for(use_tunneled), in_flight))
}

fn live_tab_controller_count(env_mgr: &Mutex<SharedTabEnvManager>, use_tunneled: bool) -> usize {
    let mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
    if use_tunneled {
        mgr.live_tunneled_controllers.load(Ordering::Acquire)
    } else {
        mgr.live_direct_controllers.load(Ordering::Acquire)
    }
}

fn invalidate_tab_env_if_idle(env_mgr: &Mutex<SharedTabEnvManager>, use_tunneled: bool) {
    let stale_spare = {
        let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        let live = if use_tunneled {
            mgr.live_tunneled_controllers.load(Ordering::Acquire)
        } else {
            mgr.live_direct_controllers.load(Ordering::Acquire)
        };
        let in_flight = if use_tunneled {
            mgr.tunneled_in_flight.load(Ordering::Acquire)
        } else {
            mgr.direct_in_flight.load(Ordering::Acquire)
        };
        if live == 0 && in_flight == 0 {
            if use_tunneled {
                mgr.invalidate_tunneled_env()
            } else {
                mgr.invalidate_direct_env()
            }
        } else {
            None
        }
    };
    drop(stale_spare);
}

/// Takes a matching spare tab or creates a fresh [`AetherWebView`] without ever holding the
/// `Mutex<SharedTabEnvManager>` lock across Win32 message pumps (`shutdown_managed_env_and_wait`,
/// `create_environment`, or `create_controller_for_profile`).
pub fn take_or_create_tab_webview_unlocked(
    env_mgr: &Mutex<SharedTabEnvManager>,
    parent_hwnd: HWND,
    spec: TabWebViewSpec,
) -> Result<AetherWebView, String> {
    let matching_spare = {
        let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        mgr.take_matching_spare(&spec)
    };
    if let Some(mut webview) = matching_spare {
        if webview.parent_hwnd() != parent_hwnd {
            webview.reparent(parent_hwnd)?;
        }
        webview.id = spec.tab_id.clone();
        finalize_tab_webview(&webview, &spec)?;
        return Ok(webview);
    }

    let profile_name = profile_name_for_tab(&spec.workspace_id, spec.is_private);
    let default_ws_uses_default = {
        let mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        mgr.storage_layout.default_ws_uses_default_profile
    };
    let opt_profile_name = controller_profile_name_for_options(
        &profile_name,
        spec.is_private,
        default_ws_uses_default,
    )
    .map(str::to_string);

    let (mut env, reused_cached_env, mut env_gen, _in_flight) =
        ensure_tab_env_unlocked(env_mgr, spec.use_tunneled_env, spec.proxy_port)?;
    let mut _in_flight_guard = Some(_in_flight);
    let hwnd = create_tab_container_hwnd(parent_hwnd, spec.bounds, spec.visible, false)?;
    let controller = match create_controller_for_profile(
        hwnd,
        &env,
        opt_profile_name.as_deref(),
        spec.is_private,
    ) {
        Ok(c) => c,
        Err(first_err) => {
            let live = live_tab_controller_count(env_mgr, spec.use_tunneled_env);
            if should_retry_stale_cached_env(reused_cached_env, live) {
                _in_flight_guard = None;
                invalidate_tab_env_if_idle(env_mgr, spec.use_tunneled_env);
                match ensure_tab_env_unlocked(env_mgr, spec.use_tunneled_env, spec.proxy_port)
                    .and_then(|(fresh_env, _, fresh_gen, fresh_guard)| {
                        env = fresh_env;
                        env_gen = fresh_gen;
                        _in_flight_guard = Some(fresh_guard);
                        create_controller_for_profile(
                            hwnd,
                            &env,
                            opt_profile_name.as_deref(),
                            spec.is_private,
                        )
                    }) {
                    Ok(c) => c,
                    Err(retry_err) => {
                        _in_flight_guard = None;
                        // SAFETY: Cleans up the unattached container HWND on the UI thread.
                        unsafe {
                            let _ = DestroyWindow(hwnd);
                        }
                        invalidate_tab_env_if_idle(env_mgr, spec.use_tunneled_env);
                        return Err(retry_err);
                    }
                }
            } else {
                _in_flight_guard = None;
                // SAFETY: Cleans up the unattached container HWND on the UI thread.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                invalidate_tab_env_if_idle(env_mgr, spec.use_tunneled_env);
                return Err(first_err);
            }
        }
    };
    // SAFETY: Queries the `ICoreWebView2` belonging to `controller` on the UI STA thread.
    let webview = match unsafe { controller.CoreWebView2() } {
        Ok(core) => core,
        Err(e) => {
            _in_flight_guard = None;
            // SAFETY: Closes failed controller and destroys container HWND on the UI STA thread.
            unsafe {
                let _ = controller.Close();
                let _ = DestroyWindow(hwnd);
            }
            invalidate_tab_env_if_idle(env_mgr, spec.use_tunneled_env);
            return Err(format!("Controller::CoreWebView2 failed: {e}"));
        }
    };

    let controller_guard = {
        let mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        let port_ok = !spec.use_tunneled_env || mgr.tunneled_proxy_port() == Some(spec.proxy_port);
        if mgr.env_gen_for(spec.use_tunneled_env) != env_gen || !port_ok {
            drop(mgr);
            _in_flight_guard = None;
            // SAFETY: Closes stale controller created before environment/proxy rotation.
            unsafe {
                let _ = controller.Close();
                let _ = DestroyWindow(hwnd);
            }
            return Err("WebView2 environment changed while creating tab controller".to_string());
        }
        mgr.note_controller_created_on_env(spec.use_tunneled_env, &webview);
        mgr.acquire_controller_guard(spec.use_tunneled_env)
    };
    drop(_in_flight_guard);

    let awv = AetherWebView {
        id: spec.tab_id.clone(),
        parent: Cell::new(parent_hwnd),
        hwnd,
        controller,
        webview,
        env,
        profile_name,
        is_private: spec.is_private,
        is_tunneled: spec.use_tunneled_env,
        closed: Cell::new(false),
        controller_guard,
    };

    finalize_tab_webview(&awv, &spec)?;
    Ok(awv)
}

/// Pre-warms a hidden `about:blank` spare [`AetherWebView`] without holding
/// `Mutex<SharedTabEnvManager>` across Win32 message pumps.
pub fn warm_spare_if_idle_unlocked(
    env_mgr: &Mutex<SharedTabEnvManager>,
    parent_hwnd: HWND,
    workspace_id: &str,
    is_private: bool,
    use_tunneled_env: bool,
    proxy_port: u16,
) -> bool {
    if parent_hwnd.is_invalid() || (use_tunneled_env && proxy_port == 0) {
        return false;
    }
    let profile_name = profile_name_for_tab(workspace_id, is_private);
    let opt_profile_name = {
        let mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        if mgr.spare.is_some() {
            return false;
        }
        controller_profile_name_for_options(
            &profile_name,
            is_private,
            mgr.storage_layout.default_ws_uses_default_profile,
        )
        .map(str::to_string)
    };
    let Ok((env, _, env_gen, _in_flight)) =
        ensure_tab_env_unlocked(env_mgr, use_tunneled_env, proxy_port)
    else {
        return false;
    };
    let Ok(hwnd) = create_tab_container_hwnd(parent_hwnd, (0, 0, 1, 1), false, false) else {
        return false;
    };
    let Ok(controller) =
        create_controller_for_profile(hwnd, &env, opt_profile_name.as_deref(), is_private)
    else {
        // SAFETY: Cleans up the unattached container HWND created on the UI thread above.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return false;
    };
    // SAFETY: Queries the `ICoreWebView2` belonging to `controller` on the UI STA thread.
    let Ok(webview) = (unsafe { controller.CoreWebView2() }) else {
        // SAFETY: Closes failed controller and destroys container HWND on the UI STA thread.
        unsafe {
            let _ = controller.Close();
            let _ = DestroyWindow(hwnd);
        }
        return false;
    };
    // SAFETY: Hides the spare controller and primes it at `about:blank` on the UI STA thread.
    unsafe {
        let _ = controller.SetIsVisible(false);
        let _ = webview.Navigate(w!("about:blank"));
    }
    let (installed, maybe_discard) = {
        let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        let port_ok = !use_tunneled_env || mgr.tunneled_proxy_port() == Some(proxy_port);
        let gen_ok = mgr.env_gen_for(use_tunneled_env) == env_gen;
        mgr.note_controller_created_on_env(use_tunneled_env, &webview);
        let controller_guard = mgr.acquire_controller_guard(use_tunneled_env);
        let wv = AetherWebView {
            id: String::new(),
            parent: Cell::new(parent_hwnd),
            hwnd,
            controller,
            webview,
            env,
            profile_name: profile_name.clone(),
            is_private,
            is_tunneled: use_tunneled_env,
            closed: Cell::new(false),
            controller_guard,
        };
        if gen_ok && port_ok && mgr.spare.is_none() {
            mgr.spare = Some(SpareTabEntry {
                webview: wv,
                profile_name,
                is_private,
                use_tunneled_env,
                proxy_port,
            });
            (true, None)
        } else {
            (false, Some(wv))
        }
    };
    drop(_in_flight);
    if let Some(discard) = maybe_discard {
        discard.close();
    }
    installed
}
