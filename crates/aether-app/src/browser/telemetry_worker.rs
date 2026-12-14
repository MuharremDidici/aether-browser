//! Shared background telemetry worker collecting process metrics off the UI thread.

use crate::events::UserEvent;
use aether_core::models::EcoMode;
use aether_core::telemetry::{ProcessRole, TelemetryCollector};
use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;

pub struct TelemetryCollectJob {
    pub window_id: Option<WindowId>,
    pub roles: HashMap<u32, ProcessRole>,
    pub tab_map: HashMap<u32, (String, String)>,
    pub eco_mode: EcoMode,
    pub active_tab_count: usize,
    pub hibernated_tab_count: usize,
    pub estimated_memory_saved_mb: u64,
    pub estimated_cpu_saved_percent: f32,
}

pub enum TelemetryJob {
    Collect(TelemetryCollectJob),
    RemoveWindow(WindowId),
}

/// Spawns the single shared process-wide telemetry worker thread.
pub fn spawn_telemetry_worker(proxy: EventLoopProxy<UserEvent>) -> Sender<TelemetryJob> {
    let (tx, rx) = mpsc::channel::<TelemetryJob>();
    let _ = std::thread::Builder::new()
        .name("aether-telemetry".into())
        .spawn(move || {
            let mut collectors: HashMap<Option<WindowId>, TelemetryCollector> = HashMap::new();
            while let Ok(first) = rx.recv() {
                // Keep the latest pending job PER WindowId so rapid multi-window ticks
                // never starve earlier windows, and drop collectors on RemoveWindow.
                let mut latest_by_win: Vec<(Option<WindowId>, TelemetryCollectJob)> = Vec::new();
                let mut apply_msg = |msg: TelemetryJob| match msg {
                    TelemetryJob::RemoveWindow(wid) => {
                        collectors.remove(&Some(wid));
                        latest_by_win.retain(|(w, _)| *w != Some(wid));
                    }
                    TelemetryJob::Collect(job) => {
                        if let Some((_, slot)) = latest_by_win
                            .iter_mut()
                            .find(|(wid, _)| *wid == job.window_id)
                        {
                            *slot = job;
                        } else {
                            latest_by_win.push((job.window_id, job));
                        }
                    }
                };
                apply_msg(first);
                for newer in rx.try_iter() {
                    apply_msg(newer);
                }
                for (wid_opt, job) in latest_by_win {
                    let collector = collectors.entry(wid_opt).or_default();
                    if !job.roles.is_empty() {
                        collector.set_tracked_processes(job.roles, job.tab_map);
                    }
                    let metrics = collector.collect(
                        job.eco_mode,
                        job.active_tab_count,
                        job.hibernated_tab_count,
                        job.estimated_memory_saved_mb,
                        job.estimated_cpu_saved_percent,
                    );
                    if let Some(wid) = wid_opt {
                        if proxy
                            .send_event(UserEvent::MetricsReady {
                                window_id: wid,
                                metrics,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                }
            }
        });
    tx
}

/// Resets per-tab resource telemetry and sums `memory_kb` and `cpu_percent` across all
/// renderer processes attributed to the same `tab_id`. Returns `true` if any tab changed.
pub(crate) fn aggregate_tab_process_metrics(
    tabs: &mut [aether_core::models::Tab],
    processes: &[aether_core::models::ProcessMetric],
) -> bool {
    let prev: Vec<(u64, f32)> = tabs.iter().map(|t| (t.memory_kb, t.cpu_percent)).collect();
    for tab in tabs.iter_mut() {
        tab.memory_kb = 0;
        tab.cpu_percent = 0.0;
    }
    for proc_m in processes {
        if let Some(ref tid) = proc_m.tab_id {
            if let Some(tab) = tabs.iter_mut().find(|t| &t.id == tid) {
                tab.memory_kb = tab.memory_kb.saturating_add(proc_m.memory_kb);
                tab.cpu_percent += proc_m.cpu_percent;
            }
        }
    }
    tabs.iter()
        .zip(prev.iter())
        .any(|(tab, &(old_mem, old_cpu))| {
            tab.memory_kb != old_mem || (tab.cpu_percent - old_cpu).abs() > 0.1
        })
}

impl super::BrowserEngine {
    pub fn request_background_metrics(&mut self, window: &tao::window::Window) {
        if self.shutdown_done || window.is_minimized() {
            return;
        }
        self.sweep_delayed_suspends();

        let hibernated = self.tabs.iter().filter(|t| t.is_hibernated).count();
        let active = self.tabs.len().saturating_sub(hibernated);
        let blocked = self
            .shield
            .lock()
            .map(|s| s.stats().total_blocked)
            .unwrap_or(0);
        let (mem_saved, cpu_saved) = self
            .hibernation_lock()
            .estimate_savings(hibernated, blocked);
        let (roles, tab_map) = self.collect_webview_roles();
        let pids: Vec<u32> = roles.keys().copied().collect();
        if !pids.is_empty() {
            self.cpu_limiter_lock().assign_pids(&pids);
            self.tracked_pids = pids;
        }

        let _ = self
            .telemetry_tx
            .send(TelemetryJob::Collect(TelemetryCollectJob {
                window_id: self.window_id,
                roles,
                tab_map,
                eco_mode: self.hibernation_lock().policy().mode,
                active_tab_count: active,
                hibernated_tab_count: hibernated,
                estimated_memory_saved_mb: mem_saved,
                estimated_cpu_saved_percent: cpu_saved,
            }));
    }

    pub fn on_metrics_ready(
        &mut self,
        metrics: aether_core::models::SystemMetrics,
        window: &tao::window::Window,
    ) {
        let pids: Vec<u32> = metrics.processes.iter().map(|p| p.pid).collect();
        if !pids.is_empty() {
            self.tracked_pids = pids;
        }

        let tab_changed = aggregate_tab_process_metrics(&mut self.tabs, &metrics.processes);
        if tab_changed {
            self.emit_tabs_throttled();
        }

        let current_ram_mb = metrics.total_memory_mb;
        self.latest_metrics = metrics.clone();
        self.emit("event:metrics-updated", serde_json::json!(metrics));

        let (ram_limit_enabled, ram_limit_mb, ram_hard_limit) = {
            let s = self.storage_lock();
            let lim = s.settings_ref().resource_limiter.clone().clamped();
            (lim.ram_limit_enabled, lim.ram_limit_mb, lim.ram_hard_limit)
        };
        if ram_limit_enabled
            && current_ram_mb > ram_limit_mb
            && self.last_ram_enforce.elapsed() >= std::time::Duration::from_secs(5)
        {
            self.last_ram_enforce = std::time::Instant::now();
            self.enforce_ram_limit(current_ram_mb, ram_limit_mb, ram_hard_limit, window);
        }
    }
}
