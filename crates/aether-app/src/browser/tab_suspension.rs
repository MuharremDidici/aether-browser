//! Tab hibernation, suspension/resume, RAM limit enforcement, Eco throttling, and Shield refresh.

use super::{BrowserEngine, WebViewVisualState};
use crate::limiter;
use crate::webview2_hooks;
use aether_core::hibernation::select_tabs_for_ram_limit;
#[cfg(test)]
use aether_core::models::ProcessMetric;
use aether_core::models::{
    now_millis, EcoMode, EcoPolicy, ResourceLimiterConfig, Tab, INTERNAL_PROTOCOL,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tao::window::Window;

const BG_TRIM_COOLDOWN_MS: u64 = 5_000;
static LAST_BG_TRIM_MS: AtomicU64 = AtomicU64::new(0);
static BG_TRIM_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
pub(super) fn select_trim_target_pids(
    processes: &[ProcessMetric],
    visible_tab_ids: &[String],
    target_tab_id: Option<&str>,
) -> Vec<u32> {
    super::process_attribution::TabPidCache::default().select_target_pids(
        visible_tab_ids,
        target_tab_id,
        processes,
    )
}

pub(super) fn select_bg_gc_targets(tabs: &[Tab], visible_tab_ids: &[String]) -> Vec<String> {
    tabs.iter()
        .filter(|t| {
            !t.is_hibernated
                && !t.is_suspended
                && !t.is_audible
                && !t.is_pip
                && !visible_tab_ids.iter().any(|v| v == &t.id)
                && !is_non_suspendable_url(&t.url)
        })
        .map(|t| t.id.clone())
        .collect()
}

/// Records a WebView's low-memory usage target without breaking `should_force_hide_webview`:
/// mutates existing entries in place, and when recording `low_memory = true` for a missing entry
/// on a verified non-visible background tab, invokes `hide_webview` (`set_visible(false)`) first.
pub(super) fn record_low_memory_for_hidden_tab(
    tab_visual_state: &mut HashMap<String, WebViewVisualState>,
    tab_id: &str,
    low_memory: bool,
    mut hide_webview: impl FnMut(),
) {
    if let Some(entry) = tab_visual_state.get_mut(tab_id) {
        entry.low_memory = low_memory;
    } else if low_memory {
        hide_webview();
        tab_visual_state.insert(
            tab_id.to_string(),
            WebViewVisualState {
                visible: false,
                low_memory: true,
            },
        );
    }
}

pub(super) fn should_schedule_bg_trim(now_ms: u64, last_trim_ms: u64) -> bool {
    last_trim_ms == 0 || now_ms.saturating_sub(last_trim_ms) >= BG_TRIM_COOLDOWN_MS
}

struct BgTrimGuard;

impl Drop for BgTrimGuard {
    fn drop(&mut self) {
        BG_TRIM_IN_FLIGHT.store(false, Ordering::Release);
    }
}

fn schedule_background_trim(pids: Vec<u32>) {
    if pids.is_empty() {
        return;
    }
    let now = now_millis();
    let prev = LAST_BG_TRIM_MS.load(Ordering::Acquire);
    if !should_schedule_bg_trim(now, prev) {
        return;
    }
    if BG_TRIM_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    LAST_BG_TRIM_MS.store(now, Ordering::Release);
    if let Err(err) = super::bg_pool::shared_bg_io_pool().submit(move || {
        let _guard = BgTrimGuard;
        let _ = limiter::trim_process_memory_filtered(&pids, &[]);
    }) {
        eprintln!("[aether] failed to submit background memory trim job: {err}");
        BG_TRIM_IN_FLIGHT.store(false, Ordering::Release);
    }
}

impl BrowserEngine {
    /// Clears Windows EcoQoS CPU throttling on every renderer PID attributed to `tab_id`
    /// so activated/resumed foreground tabs are never stuck in efficiency-core priority inversion.
    pub(super) fn clear_eco_qos_for_tab(&mut self, tab_id: &str) {
        if self.telemetry.tab_pid_cache.has_eco_qos_pids()
            && !self.telemetry.tab_pid_cache.has_tab(tab_id)
        {
            self.refresh_tab_pid_cache();
        }
        let pids = self
            .telemetry
            .tab_pid_cache
            .pids_for_tab(tab_id, &self.telemetry.latest_metrics.processes);
        for pid in pids {
            let _ = limiter::set_process_eco_qos(pid, false);
            self.telemetry.tab_pid_cache.mark_eco_qos(pid, false);
        }
    }

    /// Resumes a suspended tab WebView (if suspended) and immediately clears EcoQoS on its renderer PIDs.
    pub(super) fn resume_suspended_tab_if_needed(&mut self, tab_id: &str) -> bool {
        let was_suspended = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .is_some_and(|t| t.is_suspended);
        if !was_suspended {
            return false;
        }
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            webview2_hooks::resume_webview(wv);
        }
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.is_suspended = false;
        }
        self.tab_state.pending_suspend_tabs.remove(tab_id);
        self.clear_eco_qos_for_tab(tab_id);
        true
    }

    fn release_tab_process_and_trim(&mut self, idx: usize, tab_id: &str, window: &Window) {
        if self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        self.tabs[idx].is_hibernated = true;
        self.tabs[idx].is_suspended = false;
        self.tabs[idx].is_loading = false;
        self.tabs[idx].is_audible = false;
        self.tabs[idx].media_paused = false;
        self.tabs[idx].is_pip = false;
        self.tabs[idx].memory_kb = 0;
        self.tabs[idx].cpu_percent = 0.0;
        let trim_enabled = self.hibernation_lock().policy().memory_trim_enabled;
        let target_pids = if trim_enabled {
            if self.telemetry.tab_pid_cache.is_empty()
                || !self.telemetry.tab_pid_cache.has_tab(tab_id)
            {
                self.refresh_tab_pid_cache();
            }
            let visible = self.visible_tab_ids();
            self.telemetry.tab_pid_cache.select_target_pids(
                &visible,
                Some(tab_id),
                &self.telemetry.latest_metrics.processes,
            )
        } else {
            Vec::new()
        };
        self.remove_tab_webview(tab_id);
        schedule_background_trim(target_pids);
        self.layout_webviews(window);
        self.emit_tabs_now();
    }

    pub fn hibernate_tab(&mut self, tab_id: &str, window: &Window) -> bool {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        if self.tabs[idx].is_hibernated {
            return true;
        }
        self.release_tab_process_and_trim(idx, tab_id, window);
        true
    }

    pub fn kill_tab_process(&mut self, tab_id: &str, window: &Window) -> bool {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        if self.tabs[idx].url.starts_with(INTERNAL_PROTOCOL) {
            return false;
        }
        self.release_tab_process_and_trim(idx, tab_id, window);
        true
    }

    pub fn wake_tab(&mut self, tab_id: &str, window: &Window) -> bool {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        let was_suspended = self.tabs[idx].is_suspended;
        self.tabs[idx].is_hibernated = false;
        self.tabs[idx].is_suspended = false;
        self.tabs[idx].last_active_at = now_millis();
        self.tab_state.pending_suspend_tabs.remove(tab_id);
        let url = self.tabs[idx].url.clone();
        if self.tab_state.pending_env_migration_tabs.remove(tab_id) {
            self.remove_tab_webview(tab_id);
        } else if was_suspended {
            if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                webview2_hooks::resume_webview(wv);
            }
        }
        self.clear_eco_qos_for_tab(tab_id);
        if !url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(tab_id, &url, window);
        }
        self.layout_webviews(window);
        self.apply_eco_throttle_for_tab(tab_id);
        self.emit_tabs_now();
        true
    }

    pub(super) fn refresh_all_tab_shields(&self) {
        // Snapshot config and cosmetic scripts under the read lock, then drop the lock before COM calls.
        let snapshot = self.runtime.shield.read().ok().map(|guard| {
            let cfg = guard.config();
            let block_3p = cfg.enabled && cfg.block_third_party_cookies;
            let strict_tp = cfg.enabled && cfg.strict_tracking_prevention;
            let scripts: Vec<(String, String)> = self
                .tab_state
                .tab_webviews
                .keys()
                .map(|tid| {
                    let tab_url = self
                        .tabs
                        .iter()
                        .find(|t| &t.id == tid)
                        .map(|t| t.url.as_str())
                        .unwrap_or("");
                    (tid.clone(), guard.cosmetic_script(tab_url))
                })
                .collect();
            (block_3p, strict_tp, scripts)
        });
        if let Some((block_3p, strict_tp, scripts)) = snapshot {
            for (tid, cosmetic_js) in scripts {
                if let Some(wv) = self.tab_state.tab_webviews.get(&tid) {
                    webview2_hooks::theme_eco::update_tracking_prevention_with_strict(
                        wv, block_3p, strict_tp,
                    );
                    webview2_hooks::refresh_tab_shield_script_with_js(wv, &tid, &cosmetic_js);
                }
            }
        }
    }

    pub(super) fn apply_network_limiter_all(&self, cfg: &ResourceLimiterConfig) {
        for (tid, wv) in &self.tab_state.tab_webviews {
            let is_web = self
                .tabs
                .iter()
                .find(|t| &t.id == tid)
                .map(|t| !t.is_hibernated && !t.url.starts_with(INTERNAL_PROTOCOL))
                .unwrap_or(false);
            if is_web {
                webview2_hooks::apply_network_throttle_cdp(
                    wv,
                    cfg.network_limit_enabled,
                    cfg.network_download_kbps,
                    cfg.network_upload_kbps,
                );
            }
        }
    }

    pub(super) fn apply_memory_target_all(&mut self) {
        let policy = self.hibernation_lock().policy();
        let low_bg = should_apply_low_memory_target(&policy);
        let visible = self.visible_tab_ids();
        let tab_ids: Vec<String> = self.tab_state.tab_webviews.keys().cloned().collect();
        for tid in tab_ids {
            if let Some(wv) = self.tab_state.tab_webviews.get(&tid) {
                let is_vis = visible.iter().any(|id| id == &tid);
                let is_protected = self
                    .tabs
                    .iter()
                    .find(|t| t.id == tid)
                    .map(|t| t.is_audible || t.is_pip)
                    .unwrap_or(false)
                    || self
                        .tab_state
                        .tab_media_states
                        .get(&tid)
                        .map(|m| m.is_pip)
                        .unwrap_or(false);
                let target_low = low_bg && !is_vis && !is_protected;
                let prev_low = self
                    .tab_state
                    .tab_visual_state
                    .get(&tid)
                    .map(|s| s.low_memory)
                    .unwrap_or(false);
                if prev_low != target_low
                    && webview2_hooks::set_memory_usage_target_low(wv, target_low)
                {
                    record_low_memory_for_hidden_tab(
                        &mut self.tab_state.tab_visual_state,
                        &tid,
                        target_low,
                        || {
                            let _ = wv.set_visible(false);
                        },
                    );
                }
            }
        }
    }

    pub(super) fn sync_shared_background_tabs_flag(&self) {
        let visible = self.visible_tab_ids();
        let has_bg = self.tab_state.tab_webviews.keys().any(|tid| {
            !visible.iter().any(|v| v == tid)
                && self
                    .tabs
                    .iter()
                    .find(|t| &t.id == tid)
                    .map(|t| !t.is_hibernated)
                    .unwrap_or(false)
        });
        if update_bg_tabs_flag(&self.runtime.shared_has_background_tabs, has_bg) {
            self.runtime.notify_ticker();
        }
    }

    pub(super) fn apply_eco_throttle_for_tab(&self, tab_id: &str) {
        self.sync_shared_background_tabs_flag();
        self.apply_eco_throttle_for_tab_inner(tab_id);
    }

    fn apply_eco_throttle_for_tab_inner(&self, tab_id: &str) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.is_hibernated || tab.url.starts_with(INTERNAL_PROTOCOL) {
            return;
        }
        let Some(wv) = self.tab_state.tab_webviews.get(tab_id) else {
            return;
        };
        let policy = self.hibernation_lock().policy();
        let visible = self.visible_tab_ids();
        let is_bg = !visible.iter().any(|id| id == tab_id);
        let is_pip = tab.is_pip
            || self
                .tab_state
                .tab_media_states
                .get(tab_id)
                .map(|m| m.is_pip)
                .unwrap_or(false);
        let throttle = policy.throttle_background_tabs && is_bg && !tab.is_audible && !is_pip;
        let suspend_media = policy.suspend_audioless_background_media && throttle;
        let max_fps = if throttle {
            policy.background_frame_rate.max(1)
        } else {
            webview2_hooks::theme_eco::detect_primary_monitor_refresh_hz()
        };
        webview2_hooks::apply_background_eco_throttle_for_tab(
            wv,
            tab_id,
            throttle,
            suspend_media,
            max_fps,
        );
    }

    pub(super) fn apply_eco_throttle_all(&self) {
        self.sync_shared_background_tabs_flag();
        let tab_ids: Vec<String> = self.tab_state.tab_webviews.keys().cloned().collect();
        for tid in tab_ids {
            self.apply_eco_throttle_for_tab_inner(&tid);
        }
    }

    pub(super) fn enforce_ram_limit(
        &mut self,
        current_ram_mb: u64,
        limit_mb: u64,
        hard_limit: bool,
        window: &Window,
    ) {
        let visible = self.visible_tab_ids();
        let policy = self.hibernation_lock().policy();
        if should_trim_memory(&policy) {
            if self.telemetry.tab_pid_cache.is_empty() {
                self.refresh_tab_pid_cache();
            }
            let bg_pids = self.telemetry.tab_pid_cache.select_target_pids(
                &visible,
                None,
                &self.telemetry.latest_metrics.processes,
            );
            schedule_background_trim(bg_pids);
        }
        let active_refs: Vec<&str> = visible.iter().map(String::as_str).collect();
        let victims = select_tabs_for_ram_limit(&self.tabs, &active_refs, current_ram_mb, limit_mb);
        for id in victims {
            if self
                .tab_state
                .tab_media_states
                .get(&id)
                .map(|m| m.is_pip)
                .unwrap_or(false)
            {
                continue;
            }
            if hard_limit {
                self.hibernate_tab(&id, window);
            } else if !self.tab_state.pending_suspend_tabs.contains_key(&id) {
                let already_suspended = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.is_suspended)
                    .unwrap_or(true);
                if !already_suspended {
                    if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                        if webview2_hooks::set_memory_usage_target_low(wv, true) {
                            record_low_memory_for_hidden_tab(
                                &mut self.tab_state.tab_visual_state,
                                &id,
                                true,
                                || {
                                    let _ = wv.set_visible(false);
                                },
                            );
                        }
                        self.tab_state
                            .pending_suspend_tabs
                            .insert(id.clone(), Instant::now());
                        webview2_hooks::suspend_webview(wv, id, self.proxy.clone());
                    }
                }
            }
        }
    }

    pub fn on_tab_suspend_completed(&mut self, tab_id: String, succeeded: bool) {
        let was_pending = self
            .tab_state
            .pending_suspend_tabs
            .remove(&tab_id)
            .is_some();
        let is_visible = self.visible_tab_ids().iter().any(|id| id == &tab_id);
        let is_pip_state = self
            .tab_state
            .tab_media_states
            .get(&tab_id)
            .map(|m| m.is_pip)
            .unwrap_or(false);
        let can_stay_suspended = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| !t.is_hibernated && !t.is_pinned && !t.is_audible && !t.is_pip)
            .unwrap_or(false);

        if succeeded && was_pending && !is_visible && !is_pip_state && can_stay_suspended {
            if self.telemetry.tab_pid_cache.is_empty()
                || !self.telemetry.tab_pid_cache.has_tab(&tab_id)
            {
                self.refresh_tab_pid_cache();
            }
            let visible = self.visible_tab_ids();
            let pids = self.telemetry.tab_pid_cache.select_target_pids(
                &visible,
                Some(&tab_id),
                &self.telemetry.latest_metrics.processes,
            );
            for pid in pids {
                let _ = limiter::set_process_eco_qos(pid, true);
                self.telemetry.tab_pid_cache.mark_eco_qos(pid, true);
            }
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.is_suspended = true;
                self.emit_tabs_now();
            }
        } else {
            if succeeded {
                if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                    webview2_hooks::resume_webview(wv);
                }
            }
            self.clear_eco_qos_for_tab(&tab_id);
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.is_suspended = false;
            }
        }
    }

    pub fn sweep_delayed_suspends(&mut self) {
        let policy = self.hibernation_lock().policy();
        self.tab_state
            .pending_suspend_tabs
            .retain(|_, ts| now_instant_age_ok(*ts));
        if !should_sweep_delayed_suspend(&policy) {
            return;
        }
        let visible = self.visible_tab_ids();
        let now = now_millis();
        let candidates: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| {
                let is_pip_state = self
                    .tab_state
                    .tab_media_states
                    .get(&t.id)
                    .map(|m| m.is_pip)
                    .unwrap_or(false);
                let is_pending = self.tab_state.pending_suspend_tabs.contains_key(&t.id);
                is_tab_eligible_for_delayed_suspend(
                    t,
                    &visible,
                    is_pip_state,
                    is_pending,
                    now,
                    &policy,
                )
            })
            .map(|t| t.id.clone())
            .collect();

        if !candidates.is_empty() {
            self.refresh_tab_pid_cache();
        }
        for id in candidates {
            if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                if policy.memory_usage_target_low
                    && webview2_hooks::set_memory_usage_target_low(wv, true)
                {
                    record_low_memory_for_hidden_tab(
                        &mut self.tab_state.tab_visual_state,
                        &id,
                        true,
                        || {
                            let _ = wv.set_visible(false);
                        },
                    );
                }
                self.tab_state
                    .pending_suspend_tabs
                    .insert(id.clone(), Instant::now());
                webview2_hooks::suspend_webview(wv, id, self.proxy.clone());
            }
        }
    }

    pub fn sweep_idle_tabs(&mut self, window: &Window) {
        self.sync_scheduled_themes_if_changed();
        self.sweep_delayed_suspends();
        self.check_vault_auto_lock();
        let now = now_millis();
        let active_ref = self.tab_state.active_tab_id.clone();
        let (policy, to_hibernate) = {
            let hib = self.hibernation_lock();
            (
                hib.policy(),
                hib.find_tabs_to_hibernate(
                    &self.tabs,
                    active_ref.as_deref(),
                    &self.tab_state.split_view,
                    now,
                ),
            )
        };
        for id in to_hibernate {
            self.hibernate_tab(&id, window);
        }
        let visible = self.visible_tab_ids();
        let bg_gc_targets = select_bg_gc_targets(&self.tabs, &visible);
        if should_run_aggressive_gc(
            &policy,
            self.telemetry.last_aggressive_gc_ms,
            now,
            !bg_gc_targets.is_empty(),
            self.telemetry.latest_metrics.total_memory_mb,
        ) {
            for tid in bg_gc_targets {
                if let Some(wv) = self.tab_state.tab_webviews.get(&tid) {
                    let _ = webview2_hooks::cdp::collect_garbage_cdp(wv);
                }
            }
            self.telemetry.last_aggressive_gc_ms = now;
        }
        if policy.memory_usage_target_low {
            self.invalidate_spare_tab_if_needed();
        } else {
            self.warm_spare_tab_if_idle(window);
        }
    }
}

fn update_bg_tabs_flag(flag: &AtomicBool, has_bg: bool) -> bool {
    flag.swap(has_bg, Ordering::AcqRel) != has_bg
}

fn is_non_suspendable_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("about:blank")
        || trimmed
            .get(..INTERNAL_PROTOCOL.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(INTERNAL_PROTOCOL))
}

pub(super) fn should_sweep_delayed_suspend(policy: &EcoPolicy) -> bool {
    (policy.throttle_background_tabs && policy.try_suspend_delay_secs > 0)
        || matches!(policy.mode, EcoMode::UltraEco)
}

pub(super) fn is_tab_eligible_for_delayed_suspend(
    tab: &Tab,
    visible_tab_ids: &[String],
    is_pip_state: bool,
    is_pending: bool,
    now_ms: u64,
    policy: &EcoPolicy,
) -> bool {
    if !should_sweep_delayed_suspend(policy) {
        return false;
    }
    !tab.is_hibernated
        && !tab.is_suspended
        && !tab.is_loading
        && !tab.is_pinned
        && !tab.is_audible
        && !tab.is_pip
        && !is_pip_state
        && !visible_tab_ids.iter().any(|v| v == &tab.id)
        && !is_non_suspendable_url(&tab.url)
        && !is_pending
        && now_ms.saturating_sub(tab.last_active_at)
            >= compute_low_memory_suspend_delay_ms(policy.try_suspend_delay_secs)
}

pub(super) fn should_trim_memory(policy: &EcoPolicy) -> bool {
    policy.memory_trim_enabled
}

pub(super) fn should_apply_low_memory_target(policy: &EcoPolicy) -> bool {
    policy.memory_usage_target_low || policy.aggressive_gc
}

const AGGRESSIVE_GC_COOLDOWN_MS: u64 = 120_000;
const AGGRESSIVE_GC_RAM_THRESHOLD_MB: u64 = 768;

pub(super) fn should_run_aggressive_gc(
    policy: &EcoPolicy,
    last_gc_ms: u64,
    now_ms: u64,
    has_background_tabs: bool,
    total_memory_mb: u64,
) -> bool {
    if !policy.aggressive_gc || !has_background_tabs {
        return false;
    }
    if now_ms.saturating_sub(last_gc_ms) < AGGRESSIVE_GC_COOLDOWN_MS {
        return false;
    }
    matches!(policy.mode, EcoMode::UltraEco) || total_memory_mb >= AGGRESSIVE_GC_RAM_THRESHOLD_MB
}

pub(crate) fn compute_low_memory_suspend_delay_ms(try_suspend_delay_secs: u64) -> u64 {
    try_suspend_delay_secs.saturating_mul(1000)
}

fn now_instant_age_ok(ts: Instant) -> bool {
    ts.elapsed() < Duration::from_secs(30)
}

#[cfg(test)]
mod tests {
    use super::{
        select_trim_target_pids, should_apply_low_memory_target, should_run_aggressive_gc,
        should_schedule_bg_trim, BG_TRIM_COOLDOWN_MS,
    };
    use aether_core::models::{EcoMode, EcoPolicy, ProcessMetric};

    fn proc_m(pid: u32, proc_type: &str, tab_id: Option<&str>) -> ProcessMetric {
        ProcessMetric {
            pid,
            proc_type: proc_type.into(),
            name: format!("proc-{pid}"),
            cpu_percent: 0.0,
            memory_kb: 1024,
            tab_id: tab_id.map(str::to_string),
            tab_title: None,
        }
    }

    #[test]
    fn select_trim_target_pids_excludes_foreground_browser_and_gpu_pids() {
        let procs = vec![
            proc_m(100, "Browser", None),
            proc_m(101, "GPU", None),
            proc_m(200, "Renderer", Some("active-tab")),
            proc_m(201, "Renderer", Some("bg-tab-1")),
            proc_m(202, "Renderer", Some("bg-tab-2")),
            // Shared renderer PID hosting both active-tab and bg-tab-3 must NOT be trimmed
            proc_m(200, "Renderer", Some("bg-tab-3")),
        ];
        let visible = vec!["active-tab".to_string()];

        assert_eq!(
            select_trim_target_pids(&procs, &visible, Some("bg-tab-1")),
            vec![201]
        );
        assert!(select_trim_target_pids(&procs, &visible, Some("bg-tab-3")).is_empty());
        assert!(select_trim_target_pids(&procs, &visible, Some("active-tab")).is_empty());
        assert_eq!(
            select_trim_target_pids(&procs, &visible, None),
            vec![201, 202]
        );
    }

    #[test]
    fn trim_cooldown_and_eco_policy_helpers_enforce_bounds() {
        assert!(should_schedule_bg_trim(10_000, 0));
        assert!(!should_schedule_bg_trim(
            10_000,
            10_000 - BG_TRIM_COOLDOWN_MS + 1
        ));
        assert!(should_schedule_bg_trim(
            10_000,
            10_000 - BG_TRIM_COOLDOWN_MS
        ));

        let mut pol = EcoPolicy {
            memory_usage_target_low: false,
            aggressive_gc: false,
            ..Default::default()
        };
        assert!(!should_apply_low_memory_target(&pol));
        assert!(!should_run_aggressive_gc(&pol, 0, 200_000, true, 1024));

        pol.aggressive_gc = true;
        assert!(should_apply_low_memory_target(&pol));
        assert!(!should_run_aggressive_gc(&pol, 0, 200_000, false, 1024));
        // Low-RAM idle tabs do not trigger CDP GC in default Eco mode.
        assert!(!should_run_aggressive_gc(&pol, 0, 120_000, true, 256));
        assert!(should_run_aggressive_gc(&pol, 0, 120_000, true, 1024));
        assert!(!should_run_aggressive_gc(&pol, 10_000, 129_999, true, 1024));
    }

    #[test]
    fn compute_low_memory_suspend_delay_honors_configured_eco_policy_delays() {
        use super::compute_low_memory_suspend_delay_ms;
        assert_eq!(
            compute_low_memory_suspend_delay_ms(
                EcoPolicy::for_mode(EcoMode::Performance).try_suspend_delay_secs
            ),
            0
        );
        assert_eq!(
            compute_low_memory_suspend_delay_ms(
                EcoPolicy::for_mode(EcoMode::UltraEco).try_suspend_delay_secs
            ),
            5_000
        );
        assert_eq!(
            compute_low_memory_suspend_delay_ms(
                EcoPolicy::for_mode(EcoMode::Eco).try_suspend_delay_secs
            ),
            10_000
        );
        assert_eq!(
            compute_low_memory_suspend_delay_ms(
                EcoPolicy::for_mode(EcoMode::Balanced).try_suspend_delay_secs
            ),
            30_000
        );
    }

    #[test]
    fn balanced_mode_suspends_idle_background_tabs_and_respects_guards() {
        use super::{
            is_tab_eligible_for_delayed_suspend, should_sweep_delayed_suspend, should_trim_memory,
        };
        use aether_core::models::Tab;

        fn mk_tab(id: &str, url: &str, last_active_at: u64) -> Tab {
            Tab {
                id: id.into(),
                url: url.into(),
                title: id.into(),
                favicon: String::new(),
                workspace_id: "ws-default".into(),
                group_id: None,
                island_id: None,
                is_pinned: false,
                is_private: false,
                is_loading: false,
                is_audible: false,
                is_muted: false,
                is_pip: false,
                is_hibernated: false,
                is_suspended: false,
                media_paused: false,
                can_go_back: false,
                can_go_forward: false,
                zoom_factor: 1.0,
                last_active_at,
                memory_kb: 0,
                cpu_percent: 0.0,
                blocked_count: None,
                parent_tab_id: None,
                scroll_y: None,
                thumbnail_url: None,
                pin_tier: "none".into(),
                essential_container_id: None,
                folder_id: None,
                last_touched_at: last_active_at,
            }
        }

        let balanced = EcoPolicy::for_mode(EcoMode::Balanced);
        assert!(!balanced.memory_usage_target_low);
        assert!(should_sweep_delayed_suspend(&balanced));
        assert!(should_trim_memory(&balanced));

        let perf = EcoPolicy::for_mode(EcoMode::Performance);
        assert!(!should_sweep_delayed_suspend(&perf));
        assert!(!should_trim_memory(&perf));

        let now = 100_000;
        let visible = vec!["active".to_string()];

        // Eligible after 30s in Balanced mode even though memory_usage_target_low is false
        let bg_ready = mk_tab("bg", "https://example.com", now - 30_000);
        assert!(is_tab_eligible_for_delayed_suspend(
            &bg_ready, &visible, false, false, now, &balanced
        ));
        assert!(!is_tab_eligible_for_delayed_suspend(
            &bg_ready, &visible, false, false, now, &perf
        ));

        // Not yet past 30s delay
        let bg_fresh = mk_tab("bg-fresh", "https://example.com", now - 29_999);
        assert!(!is_tab_eligible_for_delayed_suspend(
            &bg_fresh, &visible, false, false, now, &balanced
        ));

        // Loading tabs and about:blank / internal tabs must not be suspended
        let mut loading = mk_tab("loading", "https://example.com", now - 60_000);
        loading.is_loading = true;
        assert!(!is_tab_eligible_for_delayed_suspend(
            &loading, &visible, false, false, now, &balanced
        ));

        let blank = mk_tab("blank", "about:blank", now - 60_000);
        assert!(!is_tab_eligible_for_delayed_suspend(
            &blank, &visible, false, false, now, &balanced
        ));

        let internal = mk_tab("internal", "aether://settings", now - 60_000);
        assert!(!is_tab_eligible_for_delayed_suspend(
            &internal, &visible, false, false, now, &balanced
        ));

        // Active/visible, pinned, audible, PiP, and pending tabs are excluded
        let active = mk_tab("active", "https://example.com", now - 60_000);
        assert!(!is_tab_eligible_for_delayed_suspend(
            &active, &visible, false, false, now, &balanced
        ));
        assert!(!is_tab_eligible_for_delayed_suspend(
            &bg_ready, &visible, true, false, now, &balanced
        ));
        assert!(!is_tab_eligible_for_delayed_suspend(
            &bg_ready, &visible, false, true, now, &balanced
        ));
    }

    #[test]
    fn record_low_memory_never_fabricates_hidden_state_without_hiding_webview() {
        use super::{record_low_memory_for_hidden_tab, WebViewVisualState};
        use std::collections::HashMap;

        let mut states = HashMap::new();
        let mut hide_calls = 0usize;

        // Missing entry + low_memory=false does not insert a synthetic visible:false record.
        record_low_memory_for_hidden_tab(&mut states, "missing-normal", false, || {
            hide_calls += 1;
        });
        assert!(!states.contains_key("missing-normal"));
        assert_eq!(hide_calls, 0);

        // Missing entry + low_memory=true explicitly hides first, then records visible:false.
        record_low_memory_for_hidden_tab(&mut states, "missing-bg", true, || {
            hide_calls += 1;
        });
        assert_eq!(hide_calls, 1);
        assert_eq!(
            states.get("missing-bg"),
            Some(&WebViewVisualState {
                visible: false,
                low_memory: true,
            })
        );

        // Existing entry is mutated in place without re-invoking hide or clobbering `visible`.
        states.insert(
            "existing".to_string(),
            WebViewVisualState {
                visible: true,
                low_memory: false,
            },
        );
        record_low_memory_for_hidden_tab(&mut states, "existing", true, || {
            hide_calls += 1;
        });
        assert_eq!(hide_calls, 1);
        assert_eq!(
            states.get("existing"),
            Some(&WebViewVisualState {
                visible: true,
                low_memory: true,
            })
        );
    }

    #[test]
    fn update_bg_tabs_flag_only_signals_on_actual_transition() {
        use super::update_bg_tabs_flag;
        use std::sync::atomic::AtomicBool;

        let flag = AtomicBool::new(false);
        assert!(!update_bg_tabs_flag(&flag, false));
        assert!(update_bg_tabs_flag(&flag, true));
        assert!(!update_bg_tabs_flag(&flag, true));
        assert!(update_bg_tabs_flag(&flag, false));
    }
}
