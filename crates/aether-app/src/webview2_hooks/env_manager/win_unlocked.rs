//! Lock-free WebView2 environment and controller creation helpers that never hold
//! `Mutex<SharedTabEnvManager>` across Win32 message pumps.

use super::config::{
    should_retry_stale_cached_env, ChromeWebViewSpec, TabWebViewSpec, CHROME_PROFILE_NAME,
};
use super::profile::{controller_profile_name_for_options, profile_name_for_tab};
use super::win_chrome::{create_controller_for_profile_strict, finalize_chrome_webview};
use super::win_lifecycle::ManagedEnv;
use super::win_manager::{create_env_from_plan, SharedTabEnvManager, SpareTabEntry};
use super::win_tab::{create_controller_for_profile, finalize_tab_webview};
use super::win_webview::{create_tab_container_hwnd, AetherWebView, ControllerCounterGuard};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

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
