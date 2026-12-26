//! Shared background telemetry worker collecting process metrics off the UI thread.

use crate::events::UserEvent;
use aether_core::models::{EcoMode, ProcessMetric, SystemMetrics, Tab};
use aether_core::telemetry::{ProcessRole, TelemetryCollector};
use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};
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

type TrackedProcessEntry = (HashMap<u32, ProcessRole>, HashMap<u32, (String, String)>);

pub(crate) fn should_collect_telemetry(
    telemetry_ui_active: bool,
    ram_limit_enabled: bool,
    ram_limit_mb: u64,
) -> bool {
    telemetry_ui_active || (ram_limit_enabled && ram_limit_mb > 0)
}

pub(crate) fn merge_window_tracked_processes<K: Eq + std::hash::Hash>(
    per_window: &HashMap<K, TrackedProcessEntry>,
) -> TrackedProcessEntry {
    let mut roles = HashMap::new();
    let mut tab_map = HashMap::new();
    for (w_roles, w_tabs) in per_window.values() {
        for (&pid, &role) in w_roles {
            roles.insert(pid, role);
        }
        for (&pid, info) in w_tabs {
            tab_map.entry(pid).or_insert_with(|| info.clone());
        }
    }
    (roles, tab_map)
}

/// Spawns the single shared process-wide telemetry worker thread.
pub fn spawn_telemetry_worker(proxy: EventLoopProxy<UserEvent>) -> Sender<TelemetryJob> {
    let (tx, rx) = mpsc::channel::<TelemetryJob>();
    if let Err(err) = std::thread::Builder::new()
        .name("aether-telemetry".into())
        .spawn(move || {
            let mut collector = TelemetryCollector::new();
            let mut window_tracked: HashMap<Option<WindowId>, TrackedProcessEntry> = HashMap::new();
            let mut last_snapshot: Option<(Instant, SystemMetrics)> = None;

            while let Ok(first) = rx.recv() {
                // Keep the latest pending job PER WindowId so multi-window ticks coalesce
                // into a single OS-wide sysinfo collection pass per batch.
                let mut latest_by_win: Vec<(Option<WindowId>, TelemetryCollectJob)> = Vec::new();
                let mut tracked_dirty = false;
                let mut apply_msg = |msg: TelemetryJob| match msg {
                    TelemetryJob::RemoveWindow(wid) => {
                        if window_tracked.remove(&Some(wid)).is_some() {
                            tracked_dirty = true;
                        }
                        latest_by_win.retain(|(w, _)| *w != Some(wid));
                    }
                    TelemetryJob::Collect(job) => {
                        if !job.roles.is_empty() {
                            window_tracked
                                .insert(job.window_id, (job.roles.clone(), job.tab_map.clone()));
                            tracked_dirty = true;
                        }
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

                if latest_by_win.is_empty() {
                    continue;
                }

                if tracked_dirty {
                    let (merged_roles, merged_tab_map) =
                        merge_window_tracked_processes(&window_tracked);
                    if !merged_roles.is_empty() {
                        collector.set_tracked_processes(merged_roles, merged_tab_map);
                    }
                }

                let reusable = last_snapshot
                    .as_ref()
                    .filter(|(ts, _)| !tracked_dirty && ts.elapsed() < Duration::from_millis(250))
                    .map(|(_, m)| m.clone());
                let base_metrics = match reusable {
                    Some(m) => m,
                    None => {
                        let first_job = &latest_by_win[0].1;
                        let fresh = collector.collect(
                            first_job.eco_mode,
                            first_job.active_tab_count,
                            first_job.hibernated_tab_count,
                            first_job.estimated_memory_saved_mb,
                            first_job.estimated_cpu_saved_percent,
                        );
                        last_snapshot = Some((Instant::now(), fresh.clone()));
                        fresh
                    }
                };

                for (wid_opt, job) in latest_by_win {
                    if let Some(wid) = wid_opt {
                        let mut metrics = base_metrics.clone();
                        metrics.eco_mode = job.eco_mode;
                        metrics.active_tab_count = job.active_tab_count;
                        metrics.hibernated_tab_count = job.hibernated_tab_count;
                        metrics.estimated_memory_saved_mb = job.estimated_memory_saved_mb;
                        metrics.estimated_cpu_saved_percent = job.estimated_cpu_saved_percent;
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
        })
    {
        eprintln!("[aether-telemetry] failed to spawn aether-telemetry worker thread: {err}");
    }
    tx
}

/// Resets per-tab resource telemetry, sums `memory_kb` and `cpu_percent` across all renderer
/// processes attributed to the same `tab_id`, and returns a lightweight map of changed tabs
/// `{ "<tabId>": { "memoryKb": ..., "cpuPercent": ... } }`.
pub(crate) fn collect_tab_metric_deltas(
    tabs: &mut [Tab],
    processes: &[ProcessMetric],
) -> serde_json::Map<String, serde_json::Value> {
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
    let mut deltas = serde_json::Map::new();
    for (tab, &(old_mem, old_cpu)) in tabs.iter().zip(prev.iter()) {
        if tab.memory_kb != old_mem || (tab.cpu_percent - old_cpu).abs() > 0.1 {
            deltas.insert(
                tab.id.clone(),
                serde_json::json!({
                    "memoryKb": tab.memory_kb,
                    "cpuPercent": tab.cpu_percent,
                }),
            );
        }
    }
    deltas
}

/// Resets per-tab resource telemetry and sums `memory_kb` and `cpu_percent` across all
/// renderer processes attributed to the same `tab_id`. Returns `true` if any tab changed.
#[cfg(test)]
pub(crate) fn aggregate_tab_process_metrics(tabs: &mut [Tab], processes: &[ProcessMetric]) -> bool {
    !collect_tab_metric_deltas(tabs, processes).is_empty()
}

// Note: keeps `is_minimized` to preserve the 2-arg contract tested in `browser/tests/theme_eco_perf.rs:437-439`
// (outside this slice's owned files); minimized windows still sweep delayed suspends.
pub(crate) fn should_run_delayed_suspend_on_tick(shutdown_done: bool, _is_minimized: bool) -> bool {
    !shutdown_done
}

pub(crate) fn should_collect_metrics_for_window(shutdown_done: bool, is_minimized: bool) -> bool {
    !shutdown_done && !is_minimized
}

impl super::BrowserEngine {
    pub fn request_background_metrics(&mut self, window: &tao::window::Window) {
        let is_minimized = window.is_minimized();
        if !should_run_delayed_suspend_on_tick(self.session.shutdown_done, is_minimized) {
            return;
        }
        // Minimized windows still sweep delayed suspends so idle background tabs release RAM/CPU.
        self.sweep_delayed_suspends();
        if !should_collect_metrics_for_window(self.session.shutdown_done, is_minimized) {
            return;
        }

        let (ram_limit_enabled, ram_limit_mb, cpu_limit_enabled) = {
            let s = self.storage_lock();
            let lim = s.settings_ref().resource_limiter.clone().clamped();
            (
                lim.ram_limit_enabled,
                lim.ram_limit_mb,
                lim.cpu_limit_enabled,
            )
        };
        let collect_telem = should_collect_telemetry(
            self.telemetry.renderer_active,
            ram_limit_enabled,
            ram_limit_mb,
        );
        if !collect_telem {
            if cpu_limit_enabled {
                if let Some(chrome_wv) = self.chrome.chrome_webview.clone() {
                    self.refresh_chrome_process_pids(&*chrome_wv);
                }
                let (roles, tab_map) = self.collect_webview_roles();
                self.telemetry.tab_pid_cache.update_from_tab_map(&tab_map);
                let pids: Vec<u32> = roles.keys().copied().collect();
                if !pids.is_empty() {
                    self.cpu_limiter_lock().assign_pids(&pids);
                    self.telemetry.tracked_pids = pids;
                }
            }
            return;
        }

        if let Some(chrome_wv) = self.chrome.chrome_webview.clone() {
            self.refresh_chrome_process_pids(&*chrome_wv);
        }
        let hibernated = self.tabs.iter().filter(|t| t.is_hibernated).count();
        let active = self.tabs.len().saturating_sub(hibernated);
        let blocked = self
            .shield
            .read()
            .map(|s| s.stats().total_blocked)
            .unwrap_or(0);
        let (mem_saved, cpu_saved) = self
            .hibernation_lock()
            .estimate_savings(hibernated, blocked);
        let (roles, tab_map) = self.collect_webview_roles();
        self.telemetry.tab_pid_cache.update_from_tab_map(&tab_map);
        let pids: Vec<u32> = roles.keys().copied().collect();
        if !pids.is_empty() {
            self.cpu_limiter_lock().assign_pids(&pids);
            self.telemetry.tracked_pids = pids;
        }

        let _ = self
            .telemetry
            .tx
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

    pub fn on_metrics_ready(&mut self, metrics: SystemMetrics, window: &tao::window::Window) {
        let pids: Vec<u32> = metrics.processes.iter().map(|p| p.pid).collect();
        if !pids.is_empty() {
            self.telemetry.tracked_pids = pids;
        }
        self.telemetry
            .tab_pid_cache
            .update_from_metrics(&metrics.processes);

        let tab_deltas = collect_tab_metric_deltas(&mut self.tabs, &metrics.processes);
        if self.telemetry.renderer_active && !tab_deltas.is_empty() {
            self.emit(
                "event:tab-metrics-updated",
                serde_json::Value::Object(tab_deltas),
            );
        }

        let current_ram_mb = metrics.total_memory_mb;
        self.telemetry.latest_metrics = metrics.clone();
        if self.telemetry.renderer_active {
            self.emit("event:metrics-updated", serde_json::json!(metrics));
        }

        let (ram_limit_enabled, ram_limit_mb, ram_hard_limit) = {
            let s = self.storage_lock();
            let lim = s.settings_ref().resource_limiter.clone().clamped();
            (lim.ram_limit_enabled, lim.ram_limit_mb, lim.ram_hard_limit)
        };
        if ram_limit_enabled
            && current_ram_mb > ram_limit_mb
            && self.telemetry.last_ram_enforce.elapsed() >= Duration::from_secs(5)
        {
            self.telemetry.last_ram_enforce = Instant::now();
            self.enforce_ram_limit(current_ram_mb, ram_limit_mb, ram_hard_limit, window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        collect_tab_metric_deltas, merge_window_tracked_processes, should_collect_telemetry,
        TrackedProcessEntry,
    };
    use aether_core::models::{ProcessMetric, Tab};
    use aether_core::telemetry::ProcessRole;
    use std::collections::HashMap;

    fn mk_tab(id: &str) -> Tab {
        Tab {
            id: id.into(),
            url: format!("https://{id}.example"),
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
            last_active_at: 0,
            memory_kb: 0,
            cpu_percent: 0.0,
            blocked_count: None,
            parent_tab_id: None,
            scroll_y: None,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        }
    }

    #[test]
    fn skips_telemetry_when_ui_closed_and_ram_limit_disabled() {
        assert!(!should_collect_telemetry(false, false, 4096));
        assert!(!should_collect_telemetry(false, true, 0));
        assert!(should_collect_telemetry(true, false, 0));
        assert!(should_collect_telemetry(false, true, 2048));
    }

    #[test]
    fn collect_tab_metric_deltas_emits_only_changed_tabs_with_expected_keys() {
        let mut tabs = vec![mk_tab("t1"), mk_tab("t2")];
        let procs = vec![ProcessMetric {
            pid: 42,
            proc_type: "Renderer".into(),
            name: "msedgewebview2.exe".into(),
            cpu_percent: 1.5,
            memory_kb: 64_000,
            tab_id: Some("t1".into()),
            tab_title: None,
        }];
        let d1 = collect_tab_metric_deltas(&mut tabs, &procs);
        assert_eq!(d1.len(), 1);
        assert_eq!(d1["t1"]["memoryKb"], 64_000);
        assert_eq!(d1["t1"]["cpuPercent"], 1.5);
        assert!(!d1.contains_key("t2"));

        // Identical tick emits zero deltas
        let d2 = collect_tab_metric_deltas(&mut tabs, &procs);
        assert!(d2.is_empty());
    }

    #[test]
    fn merge_window_tracked_processes_combines_windows_without_losing_pids() {
        let mut per_win: HashMap<Option<u64>, TrackedProcessEntry> = HashMap::new();
        per_win.insert(
            Some(1),
            (
                HashMap::from([(101, ProcessRole::Renderer)]),
                HashMap::from([(101, ("t1".into(), "Tab 1".into()))]),
            ),
        );
        per_win.insert(
            None,
            (
                HashMap::from([(202, ProcessRole::Renderer), (101, ProcessRole::Renderer)]),
                HashMap::from([(202, ("t2".into(), "Tab 2".into()))]),
            ),
        );
        let (roles, tab_map) = merge_window_tracked_processes(&per_win);
        assert_eq!(roles.len(), 2);
        assert_eq!(tab_map.len(), 2);
        assert_eq!(tab_map.get(&101).map(|(id, _)| id.as_str()), Some("t1"));
        assert_eq!(tab_map.get(&202).map(|(id, _)| id.as_str()), Some("t2"));
    }

    #[test]
    fn system_metrics_preserves_and_serializes_dxgi_pdh_gpu_fields() {
        let metrics = super::SystemMetrics {
            gpu_vram_mb: 512.5,
            gpu_usage_pct: 18.25,
            gpu_adapter_name: Some("NVIDIA GeForce RTX 4070".into()),
            ..Default::default()
        };
        let v = serde_json::to_value(&metrics).unwrap();
        assert_eq!(v["gpuVramMB"], 512.5);
        assert_eq!(v["gpuUsagePct"], 18.25);
        assert_eq!(v["gpuAdapterName"], "NVIDIA GeForce RTX 4070");
    }
}
