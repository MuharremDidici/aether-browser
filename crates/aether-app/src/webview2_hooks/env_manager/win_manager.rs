//! Shared Direct/Tunneled WebView2 environment manager and spare-tab pool (`SharedTabEnvManager`).

use super::config::{
    env_custom_schemes, should_release_managed_env, ChromeWebViewSpec, ManagedEnvKind,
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
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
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

fn managed_env_has_exited(managed: &ManagedEnv) -> bool {
    if managed.exited.load(Ordering::Acquire) {
        return true;
    }
    let pid = managed.browser_pid.load(Ordering::Acquire);
    if pid == 0 {
        return false;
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

/// Manages ONE isolated Chrome UI `ICoreWebView2Environment`, ONE shared Direct
/// `ICoreWebView2Environment`, ONE lazy Tunneled `ICoreWebView2Environment`,
/// per-workspace profile isolation, and a single pre-warmed spare tab `AetherWebView`.
pub struct SharedTabEnvManager {
    config: TabEnvConfig,
    storage_layout: SharedTabStorageLayout,
    chrome_env: Option<ManagedEnv>,
    direct_env: Option<ManagedEnv>,
    tunneled_env: Option<(u16, ManagedEnv)>,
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
            live_chrome_controllers: Arc::new(AtomicUsize::new(0)),
            live_direct_controllers: Arc::new(AtomicUsize::new(0)),
            live_tunneled_controllers: Arc::new(AtomicUsize::new(0)),
            spare: None,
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

    pub fn invalidate_spare(&mut self) {
        self.spare = None;
    }

    pub fn invalidate_chrome_env(&mut self) {
        self.chrome_env = None;
    }

    pub fn invalidate_chrome_env_if_exited(&mut self) -> bool {
        let exited = self.chrome_env.as_ref().is_some_and(managed_env_has_exited);
        if exited {
            self.invalidate_chrome_env();
        }
        exited
    }

    #[allow(dead_code)]
    pub fn invalidate_direct_env(&mut self) {
        if self.spare.as_ref().is_some_and(|s| !s.use_tunneled_env) {
            self.spare = None;
        }
        self.direct_env = None;
    }

    #[allow(dead_code)]
    pub fn invalidate_direct_env_if_exited(&mut self) -> bool {
        let direct_exited = self.direct_env.as_ref().is_some_and(managed_env_has_exited);
        if direct_exited {
            self.invalidate_direct_env();
        }
        let chrome_exited = self.invalidate_chrome_env_if_exited();
        direct_exited || chrome_exited
    }

    pub fn invalidate_tunneled_env(&mut self) {
        if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
            self.spare = None;
        }
        self.tunneled_env = None;
    }

    /// Releases the isolated Chrome UI WebView2 environment and, when no Chrome controllers
    /// remain live on it, pumps Win32 messages until its browser process exits cleanly.
    pub fn shutdown_chrome_env_and_wait(&mut self, timeout: Duration) -> bool {
        if self.chrome_env.is_none() {
            return true;
        }
        let live = self.live_chrome_controllers.load(Ordering::Acquire);
        if !should_release_managed_env(true, live) {
            return false;
        }
        let Some(managed) = self.chrome_env.take() else {
            return true;
        };
        shutdown_managed_env_and_wait(managed, 0, timeout)
    }

    /// Releases the Direct WebView2 environment and, when no controllers remain live on it,
    /// pumps Win32 messages until `msedgewebview2.exe` flushes cookies/storage and exits.
    pub fn shutdown_direct_env_and_wait(&mut self, timeout: Duration) -> bool {
        if self.spare.as_ref().is_some_and(|s| !s.use_tunneled_env) {
            self.spare = None;
        }
        if self.direct_env.is_none() {
            return true;
        }
        let live = self.live_direct_controllers.load(Ordering::Acquire);
        if !should_release_managed_env(true, live) {
            return false;
        }
        let Some(managed) = self.direct_env.take() else {
            return true;
        };
        shutdown_managed_env_and_wait(managed, 0, timeout)
    }

    /// Releases the Tunneled WebView2 environment and, when no controllers remain live on it,
    /// pumps Win32 messages until `msedgewebview2.exe` flushes cookies/storage and exits.
    pub fn shutdown_tunneled_env_and_wait(&mut self, timeout: Duration) -> bool {
        if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
            self.spare = None;
        }
        if self.tunneled_env.is_none() {
            return true;
        }
        let live = self.live_tunneled_controllers.load(Ordering::Acquire);
        if !should_release_managed_env(true, live) {
            return false;
        }
        let Some((_, managed)) = self.tunneled_env.take() else {
            return true;
        };
        shutdown_managed_env_and_wait(managed, 0, timeout)
    }

    /// Gracefully releases all managed WebView2 environments (spare, direct, tunneled, chrome) and
    /// waits up to `timeout` for their browser processes to flush SQLite cookie/storage WALs
    /// and exit cleanly before `tao` terminates the host process.
    pub fn shutdown_all_and_wait(&mut self, timeout: Duration) {
        self.invalidate_spare();
        let start = Instant::now();
        let _ = self.shutdown_direct_env_and_wait(timeout);
        let remaining = timeout.saturating_sub(start.elapsed());
        let _ = self.shutdown_tunneled_env_and_wait(remaining);
        let remaining = timeout.saturating_sub(start.elapsed());
        let _ = self.shutdown_chrome_env_and_wait(remaining);
    }

    /// Lazily initializes and returns the isolated Chrome UI WebView2 environment.
    /// Runs in `chrome_ui_dir` (`<data_root>/chrome-ui`) and exclusively registers
    /// `aether-chrome://` custom schemes so privileged UI never shares a browser process
    /// or locks `primary_user_data_dir` across Direct <-> Tunneled tab migrations.
    pub fn ensure_chrome_env(&mut self) -> Result<ICoreWebView2Environment, String> {
        if let Some(ref managed) = self.chrome_env {
            return Ok(managed.env.clone());
        }
        let args = build_direct_env_args(
            &self.config.shield_config,
            self.config.hardware_acceleration,
            self.config.external_args.as_deref(),
        );
        let chrome_dir = self.storage_layout.chrome_ui_dir.clone();
        let chrome_schemes =
            env_custom_schemes(ManagedEnvKind::Chrome, &self.config.custom_schemes);
        let env = create_environment(
            &chrome_dir,
            args,
            self.config.enable_browser_extensions,
            self.config.fluent_overlay_scrollbars,
            chrome_schemes,
        )?;
        self.chrome_env = Some(ManagedEnv::new(env.clone(), chrome_dir));
        Ok(env)
    }

    /// Lazily initializes and returns the single shared Direct WebView2 environment.
    pub fn ensure_direct_env(&mut self) -> Result<ICoreWebView2Environment, String> {
        if let Some(ref managed) = self.direct_env {
            return Ok(managed.env.clone());
        }
        if self.tunneled_env.is_some() {
            if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
                self.spare = None;
            }
            if self.live_tunneled_controllers.load(Ordering::Acquire) == 0 {
                let _ = self.shutdown_tunneled_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
            }
        }
        let args = build_direct_env_args(
            &self.config.shield_config,
            self.config.hardware_acceleration,
            self.config.external_args.as_deref(),
        );
        let primary_dir = self.storage_layout.primary_user_data_dir.clone();
        let fallback_dir = self.storage_layout.direct_fallback_dir.clone();
        let primary_in_use_by_tunneled = self
            .tunneled_env
            .as_ref()
            .is_some_and(|(_, m)| m.user_data_dir == primary_dir);

        let direct_schemes =
            env_custom_schemes(ManagedEnvKind::Direct, &self.config.custom_schemes);
        let (chosen_dir, env) = if !primary_in_use_by_tunneled {
            match create_environment(
                &primary_dir,
                args.clone(),
                self.config.enable_browser_extensions,
                self.config.fluent_overlay_scrollbars,
                direct_schemes,
            ) {
                Ok(env) => (primary_dir, env),
                Err(primary_err) if fallback_dir != primary_dir => {
                    let env = create_environment(
                        &fallback_dir,
                        args,
                        self.config.enable_browser_extensions,
                        self.config.fluent_overlay_scrollbars,
                        direct_schemes,
                    )
                    .map_err(|fb_err| format!("{primary_err}; fallback failed: {fb_err}"))?;
                    (fallback_dir, env)
                }
                Err(err) => return Err(err),
            }
        } else {
            let env = create_environment(
                &fallback_dir,
                args,
                self.config.enable_browser_extensions,
                self.config.fluent_overlay_scrollbars,
                direct_schemes,
            )?;
            (fallback_dir, env)
        };

        let managed = ManagedEnv::new(env.clone(), chosen_dir);
        self.direct_env = Some(managed);
        Ok(env)
    }

    /// Lazily initializes and returns the shared Tunneled WebView2 environment for `proxy_port`.
    /// Never created until explicitly requested with `proxy_port > 0`.
    ///
    /// Reuses the same `primary_user_data_dir` as Direct mode once the Direct environment has
    /// exited cleanly so toggling Fast-DPI/DoH/Proxy or restarting with `autoConnectOnStart: false`
    /// never logs the user out. If another window still holds the primary UDF open, falls back
    /// to a deterministic port-free `tunneled` directory (never `tunneled-{proxy_port}`).
    pub fn ensure_tunneled_env(
        &mut self,
        proxy_port: u16,
    ) -> Result<ICoreWebView2Environment, String> {
        if let Some((cached_port, ref managed)) = self.tunneled_env {
            if cached_port == proxy_port && proxy_port > 0 {
                return Ok(managed.env.clone());
            }
        }
        if self.tunneled_env.is_some() {
            if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
                self.spare = None;
            }
            if self.live_tunneled_controllers.load(Ordering::Acquire) == 0 {
                let _ = self.shutdown_tunneled_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
            }
        }
        if self.direct_env.is_some() {
            if self.spare.as_ref().is_some_and(|s| !s.use_tunneled_env) {
                self.spare = None;
            }
            if self.live_direct_controllers.load(Ordering::Acquire) == 0 {
                let _ = self.shutdown_direct_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
            }
        }
        let args = build_tunneled_env_args(
            &self.config.shield_config,
            self.config.hardware_acceleration,
            proxy_port,
            self.config.external_args.as_deref(),
        )?;
        let primary_dir = self.storage_layout.primary_user_data_dir.clone();
        let fallback_dir = self.storage_layout.tunneled_fallback_dir.clone();
        let primary_in_use_by_direct = self
            .direct_env
            .as_ref()
            .is_some_and(|m| m.user_data_dir == primary_dir);

        let tunneled_schemes =
            env_custom_schemes(ManagedEnvKind::Tunneled, &self.config.custom_schemes);
        let (chosen_dir, env) = if !primary_in_use_by_direct {
            match create_environment(
                &primary_dir,
                args.clone(),
                self.config.enable_browser_extensions,
                self.config.fluent_overlay_scrollbars,
                tunneled_schemes,
            ) {
                Ok(env) => (primary_dir, env),
                Err(primary_err) if fallback_dir != primary_dir => {
                    let env = create_environment(
                        &fallback_dir,
                        args,
                        self.config.enable_browser_extensions,
                        self.config.fluent_overlay_scrollbars,
                        tunneled_schemes,
                    )
                    .map_err(|fb_err| format!("{primary_err}; fallback failed: {fb_err}"))?;
                    (fallback_dir, env)
                }
                Err(err) => return Err(err),
            }
        } else {
            let env = create_environment(
                &fallback_dir,
                args,
                self.config.enable_browser_extensions,
                self.config.fluent_overlay_scrollbars,
                tunneled_schemes,
            )?;
            (fallback_dir, env)
        };

        let managed = ManagedEnv::new(env.clone(), chosen_dir);
        self.tunneled_env = Some((proxy_port, managed));
        Ok(env)
    }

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

    /// Pre-warms a hidden `about:blank` spare `AetherWebView` if none is currently parked.
    pub fn warm_spare_if_idle(
        &mut self,
        parent_hwnd: HWND,
        workspace_id: &str,
        is_private: bool,
        use_tunneled_env: bool,
        proxy_port: u16,
    ) -> bool {
        if self.spare.is_some() || parent_hwnd.is_invalid() {
            return false;
        }
        if use_tunneled_env && proxy_port == 0 {
            return false;
        }
        let profile_name = profile_name_for_tab(workspace_id, is_private);
        let opt_profile_name = controller_profile_name_for_options(
            &profile_name,
            is_private,
            self.storage_layout.default_ws_uses_default_profile,
        );
        let Ok(env) = self.ensure_env_for(use_tunneled_env, proxy_port) else {
            return false;
        };
        let Ok(hwnd) = create_tab_container_hwnd(parent_hwnd, (0, 0, 1, 1), false, false) else {
            return false;
        };
        let Ok(controller) =
            create_controller_for_profile(hwnd, &env, opt_profile_name, is_private)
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
        self.note_controller_created_on_env(use_tunneled_env, &webview);
        let controller_guard = self.acquire_controller_guard(use_tunneled_env);
        // SAFETY: Hides the spare controller and primes it at `about:blank` on the UI STA thread.
        unsafe {
            let _ = controller.SetIsVisible(false);
            let _ = webview.Navigate(w!("about:blank"));
        }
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
        self.spare = Some(SpareTabEntry {
            webview: wv,
            profile_name,
            is_private,
            use_tunneled_env,
            proxy_port,
        });
        true
    }

    /// Takes a matching pre-warmed spare tab if available (and finishes configuring its
    /// init scripts, IPC, custom schemes, bounds, and navigation), or creates a new one.
    pub fn take_or_create_tab_webview(
        &mut self,
        parent_hwnd: HWND,
        spec: TabWebViewSpec,
    ) -> Result<AetherWebView, String> {
        let target_profile = profile_name_for_tab(&spec.workspace_id, spec.is_private);
        let spare_matches = self.spare.as_ref().is_some_and(|s| {
            !s.webview.is_closed()
                && s.profile_name == target_profile
                && s.is_private == spec.is_private
                && s.use_tunneled_env == spec.use_tunneled_env
                && (!spec.use_tunneled_env || s.proxy_port == spec.proxy_port)
        });

        if spare_matches {
            if let Some(mut entry) = self.spare.take() {
                if entry.webview.parent_hwnd() != parent_hwnd {
                    entry.webview.reparent(parent_hwnd)?;
                }
                entry.webview.id = spec.tab_id.clone();
                finalize_tab_webview(&entry.webview, &spec)?;
                return Ok(entry.webview);
            }
        }

        self.create_tab_webview(parent_hwnd, spec)
    }

    /// Creates a fresh [`AetherWebView`] inside `parent_hwnd` using the shared Direct or
    /// lazy Tunneled WebView2 environment and workspace/private profile options.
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
    pub fn create_chrome_webview(
        &mut self,
        parent_hwnd: HWND,
        spec: ChromeWebViewSpec,
    ) -> Result<AetherWebView, String> {
        self.invalidate_chrome_env_if_exited();
        let reused_cached_env = self.chrome_env.is_some();
        let env = self.ensure_chrome_env()?;
        let hwnd =
            create_tab_container_hwnd(parent_hwnd, spec.bounds, spec.visible, spec.z_order_bottom)?;
        let controller =
            match create_controller_for_profile_strict(hwnd, &env, CHROME_PROFILE_NAME, false) {
                Ok(c) => c,
                Err(e) => {
                    // SAFETY: Cleans up the unattached Chrome container HWND on the UI thread.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    if reused_cached_env
                        && self.live_chrome_controllers.load(Ordering::Acquire) == 0
                    {
                        self.invalidate_chrome_env();
                    }
                    return Err(e);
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
