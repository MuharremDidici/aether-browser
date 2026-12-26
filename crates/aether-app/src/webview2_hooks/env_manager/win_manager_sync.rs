//! Synchronous test-only `SharedTabEnvManager` creation helpers.

use super::config::{
    should_retry_stale_cached_env, ChromeWebViewSpec, TabWebViewSpec, CHROME_PROFILE_NAME,
};
use super::profile::{controller_profile_name_for_options, profile_name_for_tab};
use super::win_chrome::{create_controller_for_profile_strict, finalize_chrome_webview};
use super::win_lifecycle::ManagedEnv;
use super::win_manager::{create_env_from_plan, SharedTabEnvManager};
use super::win_tab::{create_controller_for_profile, finalize_tab_webview};
use super::win_webview::{create_tab_container_hwnd, AetherWebView, ControllerCounterGuard};
use std::cell::Cell;
use std::sync::atomic::Ordering;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

impl SharedTabEnvManager {
    /// Lazily initializes and returns the isolated Chrome UI WebView2 environment.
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

    /// Lazily initializes and returns the single shared Direct WebView2 environment.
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
    /// using strict `ICoreWebView2Environment10` profile isolation.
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
