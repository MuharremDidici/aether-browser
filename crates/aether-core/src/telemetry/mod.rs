#[cfg(any(windows, test))]
mod pdh_parse;
mod win_gpu;
mod win_mem;

#[cfg(test)]
mod tests;

use crate::models::{now_millis, EcoMode, GpuTelemetry, ProcessMetric, SystemMetrics};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use win_gpu::{cached_dxgi_adapter_name, PdhGpuMonitor};
use win_mem::query_private_working_set_bytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessRole {
    Browser,
    Renderer,
    Gpu,
    Utility,
    Plugin,
}

impl ProcessRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProcessRole::Browser => "Browser",
            ProcessRole::Renderer => "Renderer",
            ProcessRole::Gpu => "GPU",
            ProcessRole::Utility => "Utility",
            ProcessRole::Plugin => "Plugin",
        }
    }
}

/// Real OS-level CPU%, RAM, PDH Dedicated VRAM, and PDH GPU Engine % telemetry matching Windows Task Manager semantics:
/// - Reports Windows `PrivateWorkingSetSize` when available (avoiding shared WebView2 DLL double-counting).
/// - Normalizes CPU% by logical CPU count (0–100% total system scale).
/// - Caches the DXGI primary adapter name once (zero per-tick DXGI factory/adapter churn).
/// - Queries per-process Chromium GPU dedicated VRAM via Windows PDH (`\GPU Process Memory(*)\Dedicated Usage`)
///   and GPU 3D/Video/Compute engine utilization % via Windows PDH (`\GPU Engine(*)\Utilization Percentage`),
///   filtering `tracked_pids` directly on raw UTF-16 slices before any string allocations.
/// - Scoped strictly to Aether's own PID tree and explicitly registered WebView2 PIDs
///   so external apps' `msedgewebview2` processes (Teams, Outlook, Widgets) are NEVER included.
/// - `gpu_cpu_percent` / `gpuProcessCpuPercent` reports Chromium's GPU-process CPU usage
///   percentage rather than DXGI shader occupancy (never fabricated).
pub struct TelemetryCollector {
    sys: System,
    self_pid: Pid,
    owned_pids: HashMap<u32, ProcessRole>,
    tab_map: HashMap<u32, (String, String)>,
    tracked_pids: Vec<Pid>,
    tracked_start_times: HashMap<u32, u64>,
    tick_count: u64,
    logical_cpus: f32,
    pdh_gpu: PdhGpuMonitor,
}

pub(super) fn normalize_cpu_percent(raw_cpu: f32, logical_cpus: f32) -> f32 {
    if !raw_cpu.is_finite() || raw_cpu <= 0.0 {
        return 0.0;
    }
    (raw_cpu / logical_cpus.max(1.0)).clamp(0.0, 100.0)
}

pub(super) fn round_tenths(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

impl TelemetryCollector {
    /// Lightweight constructor: zero full-OS process scan on startup!
    pub fn new() -> Self {
        let sys = System::new();
        let self_pid = Pid::from_u32(std::process::id());
        let logical_cpus = std::thread::available_parallelism()
            .map(|n| n.get() as f32)
            .unwrap_or(1.0)
            .max(1.0);
        Self {
            sys,
            self_pid,
            owned_pids: HashMap::new(),
            tab_map: HashMap::new(),
            tracked_pids: vec![self_pid],
            tracked_start_times: HashMap::new(),
            tick_count: 0,
            logical_cpus,
            pdh_gpu: PdhGpuMonitor::new(),
        }
    }

    /// Replaces the explicitly known Aether-owned process roles & PID -> (tab_id, tab_title) map.
    pub fn set_tracked_processes(
        &mut self,
        roles: HashMap<u32, ProcessRole>,
        tab_map: HashMap<u32, (String, String)>,
    ) {
        self.owned_pids = roles;
        self.tab_map = tab_map;
        self.tracked_start_times
            .retain(|pid, _| self.owned_pids.contains_key(pid));
        for &pid in self.owned_pids.keys() {
            if let Some(proc_) = self.sys.process(Pid::from_u32(pid)) {
                self.tracked_start_times
                    .entry(pid)
                    .or_insert_with(|| proc_.start_time());
            }
        }
        self.rebuild_tracked_pid_list();
    }

    /// Registers a single WebView2 or child process PID with its role and optional tab metadata.
    pub fn register_process(
        &mut self,
        pid: u32,
        role: ProcessRole,
        tab_info: Option<(String, String)>,
    ) {
        self.owned_pids.insert(pid, role);
        if let Some(info) = tab_info {
            self.tab_map.insert(pid, info);
        }
        let p = Pid::from_u32(pid);
        if let Some(proc_) = self.sys.process(p) {
            self.tracked_start_times.insert(pid, proc_.start_time());
        } else {
            self.tracked_start_times.remove(&pid);
        }
        if !self.tracked_pids.contains(&p) {
            self.tracked_pids.push(p);
        }
    }

    fn is_pid_reused(&self, pid: u32, actual_start_time: u64) -> bool {
        self.tracked_start_times
            .get(&pid)
            .is_some_and(|&expected| expected != actual_start_time)
    }

    fn evict_pids(&mut self, pids: &[u32]) {
        if pids.is_empty() {
            return;
        }
        let dead_set: HashSet<u32> = pids.iter().copied().collect();
        self.owned_pids.retain(|pid, _| !dead_set.contains(pid));
        self.tab_map.retain(|pid, _| !dead_set.contains(pid));
        self.tracked_start_times
            .retain(|pid, _| !dead_set.contains(pid));
        self.tracked_pids
            .retain(|pid| !dead_set.contains(&pid.as_u32()));
    }

    fn rebuild_tracked_pid_list(&mut self) {
        let mut seen = HashSet::new();
        self.tracked_pids.clear();
        self.tracked_pids.push(self.self_pid);
        seen.insert(self.self_pid);
        for &pid in self.owned_pids.keys() {
            let p = Pid::from_u32(pid);
            if seen.insert(p) {
                self.tracked_pids.push(p);
            }
        }
    }

    /// Discovers direct and transitive descendants of `self_pid` (and registered roots)
    /// strictly via OS parent-PID links — never matches unrelated system `msedgewebview2` processes.
    fn rediscover_descendants(&mut self) {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );

        let mut dead_owned: Vec<u32> = Vec::new();
        let mut roots: HashSet<Pid> = HashSet::new();
        roots.insert(self.self_pid);
        for &pid in self.owned_pids.keys() {
            let p = Pid::from_u32(pid);
            if p != self.self_pid {
                match self.sys.process(p) {
                    None => dead_owned.push(pid),
                    Some(proc_) if self.is_pid_reused(pid, proc_.start_time()) => {
                        dead_owned.push(pid);
                    }
                    Some(proc_) => {
                        self.tracked_start_times
                            .entry(pid)
                            .or_insert_with(|| proc_.start_time());
                        roots.insert(p);
                    }
                }
            }
        }
        self.evict_pids(&dead_owned);

        // Build parent -> children map for fast BFS traversal of Aether's process tree
        let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
        for (&pid, proc_) in self.sys.processes() {
            if let Some(parent) = proc_.parent() {
                children.entry(parent).or_default().push(pid);
            }
        }

        let mut visited: HashSet<Pid> = HashSet::new();
        let mut queue: Vec<Pid> = roots.into_iter().collect();
        while let Some(curr) = queue.pop() {
            if !visited.insert(curr) {
                continue;
            }
            if let Some(kids) = children.get(&curr) {
                for &kid in kids {
                    if !visited.contains(&kid) {
                        queue.push(kid);
                    }
                }
            }
        }
        for &pid in self.owned_pids.keys() {
            visited.insert(Pid::from_u32(pid));
        }

        self.tracked_start_times
            .retain(|pid, _| visited.contains(&Pid::from_u32(*pid)));
        for &p in &visited {
            if p != self.self_pid {
                if let Some(proc_) = self.sys.process(p) {
                    self.tracked_start_times
                        .entry(p.as_u32())
                        .or_insert_with(|| proc_.start_time());
                }
            }
        }
        self.tracked_pids = visited.into_iter().collect();
    }

    fn classify_role(&self, pid: Pid, cmd: &[std::ffi::OsString]) -> ProcessRole {
        if pid == self.self_pid {
            return ProcessRole::Browser;
        }
        if let Some(&role) = self.owned_pids.get(&pid.as_u32()) {
            return role;
        }
        for arg in cmd {
            let s = arg.to_string_lossy();
            if s.eq_ignore_ascii_case("--type=gpu-process") {
                return ProcessRole::Gpu;
            } else if s.eq_ignore_ascii_case("--type=renderer") {
                return ProcessRole::Renderer;
            } else if s.eq_ignore_ascii_case("--type=utility") {
                return ProcessRole::Utility;
            } else if s.eq_ignore_ascii_case("--type=ppapi")
                || s.eq_ignore_ascii_case("--type=plugin")
            {
                return ProcessRole::Plugin;
            }
        }
        ProcessRole::Utility
    }

    /// Collects real OS-level metrics for tracked PIDs.
    ///
    /// Uses targeted `ProcessesToUpdate::Some(&self.tracked_pids)` whenever tracked PIDs are
    /// present, avoiding expensive periodic `ProcessesToUpdate::All` OS-wide scans unless
    /// `tracked_pids` is empty or full rediscovery is explicitly requested via
    /// `collect_with_rediscovery(..., true)`.
    pub fn collect(
        &mut self,
        eco_mode: EcoMode,
        active_tab_count: usize,
        hibernated_tab_count: usize,
        estimated_memory_saved_mb: u64,
        estimated_cpu_saved_percent: f32,
    ) -> SystemMetrics {
        self.collect_with_rediscovery(
            eco_mode,
            active_tab_count,
            hibernated_tab_count,
            estimated_memory_saved_mb,
            estimated_cpu_saved_percent,
            false,
        )
    }

    /// Collects metrics, optionally forcing an explicit full-OS descendant rediscovery scan.
    pub fn collect_with_rediscovery(
        &mut self,
        eco_mode: EcoMode,
        active_tab_count: usize,
        hibernated_tab_count: usize,
        estimated_memory_saved_mb: u64,
        estimated_cpu_saved_percent: f32,
        force_rediscover: bool,
    ) -> SystemMetrics {
        self.tick_count = self.tick_count.wrapping_add(1);
        const REDISCOVER_INTERVAL_TICKS: u64 = 60;

        if force_rediscover
            || self.tracked_pids.is_empty()
            || self.tick_count.is_multiple_of(REDISCOVER_INTERVAL_TICKS)
        {
            self.rediscover_descendants();
        } else {
            self.sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&self.tracked_pids),
                true,
                ProcessRefreshKind::nothing()
                    .with_cpu()
                    .with_memory()
                    .with_cmd(UpdateKind::OnlyIfNotSet),
            );
        }

        let mut processes = Vec::with_capacity(self.tracked_pids.len());
        let mut total_cpu = 0.0f32;
        let mut total_mem_kb = 0u64;
        let mut gpu_mem_kb = 0u64;
        let mut gpu_cpu = 0.0f32;

        let mut dead_pids: Vec<u32> = Vec::new();
        let mut newly_seen_starts: Vec<(u32, u64)> = Vec::new();
        for &pid in &self.tracked_pids {
            let Some(proc_) = self.sys.process(pid) else {
                if pid != self.self_pid {
                    dead_pids.push(pid.as_u32());
                }
                continue;
            };
            let pid_u32 = pid.as_u32();
            if pid != self.self_pid {
                let actual_start = proc_.start_time();
                if self.is_pid_reused(pid_u32, actual_start) {
                    dead_pids.push(pid_u32);
                    continue;
                }
                if !self.tracked_start_times.contains_key(&pid_u32) {
                    newly_seen_starts.push((pid_u32, actual_start));
                }
            }
            let name = proc_.name().to_string_lossy().to_string();
            let role = self.classify_role(pid, proc_.cmd());

            let normalized_cpu = normalize_cpu_percent(proc_.cpu_usage(), self.logical_cpus);
            let cpu = round_tenths(normalized_cpu);
            let mem_bytes =
                query_private_working_set_bytes(pid_u32).unwrap_or_else(|| proc_.memory());
            let mem_kb = mem_bytes / 1024;

            total_cpu += normalized_cpu;
            total_mem_kb += mem_kb;
            if role == ProcessRole::Gpu {
                gpu_mem_kb += mem_kb;
                gpu_cpu += normalized_cpu;
            }

            let (tab_id, tab_title) = self
                .tab_map
                .get(&pid_u32)
                .map(|(id, title)| (Some(id.clone()), Some(title.clone())))
                .unwrap_or((None, None));

            processes.push(ProcessMetric {
                pid: pid_u32,
                proc_type: role.as_str().into(),
                name,
                cpu_percent: cpu,
                memory_kb: mem_kb,
                tab_id,
                tab_title,
            });
        }

        for (pid_u32, start_time) in newly_seen_starts {
            self.tracked_start_times.insert(pid_u32, start_time);
        }
        self.evict_pids(&dead_pids);

        processes.sort_by_key(|p| Reverse(p.memory_kb));

        let tracked_pid_set: HashSet<u32> = processes.iter().map(|p| p.pid).collect();
        let (gpu_usage_pct, pdh_vram_mb) = self.pdh_gpu.sample_for_pids(&tracked_pid_set);
        let gpu_adapter_name = cached_dxgi_adapter_name();
        let gpu_vram_mb = if pdh_vram_mb > 0.0 {
            pdh_vram_mb
        } else {
            (gpu_mem_kb / 1024) as f64
        };
        let gpu_memory_mb = (gpu_mem_kb / 1024).max(pdh_vram_mb.round() as u64);

        SystemMetrics {
            timestamp: now_millis(),
            total_cpu_percent: round_tenths(total_cpu.clamp(0.0, 100.0)),
            total_memory_mb: total_mem_kb / 1024,
            gpu_memory_mb,
            gpu_cpu_percent: round_tenths(gpu_cpu.clamp(0.0, 100.0)),
            gpu_vram_mb,
            gpu_usage_pct,
            gpu_adapter_name,
            active_tab_count,
            hibernated_tab_count,
            estimated_memory_saved_mb,
            estimated_cpu_saved_percent,
            eco_mode,
            processes,
        }
    }

    /// Collects real PDH dedicated VRAM + PDH GPU engine utilization % + cached DXGI adapter name
    /// for currently tracked browser PIDs.
    pub fn collect_gpu_telemetry(&mut self) -> GpuTelemetry {
        let tracked_pid_set: HashSet<u32> = self.tracked_pids.iter().map(|p| p.as_u32()).collect();
        let (gpu_usage_pct, gpu_memory_mb) = self.pdh_gpu.sample_for_pids(&tracked_pid_set);
        let gpu_adapter_name = cached_dxgi_adapter_name();
        GpuTelemetry {
            gpu_memory_mb,
            gpu_usage_pct,
            gpu_adapter_name,
        }
    }
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new()
    }
}
