use crate::models::{now_millis, EcoMode, ProcessMetric, SystemMetrics};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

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

/// Real OS-level CPU% & RAM telemetry matching Windows Task Manager semantics:
/// - Reports Windows `PrivateWorkingSetSize` when available (avoiding shared WebView2 DLL double-counting).
/// - Normalizes CPU% by logical CPU count (0–100% total system scale).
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
}

fn normalize_cpu_percent(raw_cpu: f32, logical_cpus: f32) -> f32 {
    if !raw_cpu.is_finite() || raw_cpu <= 0.0 {
        return 0.0;
    }
    (raw_cpu / logical_cpus.max(1.0)).clamp(0.0, 100.0)
}

fn round_tenths(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

#[cfg(windows)]
mod win_mem {
    use std::ffi::c_void;
    use std::mem::size_of;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_VM_COUNTERS: u32 = 3;

    struct HandleGuard(*mut c_void);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct ProcessMemoryCountersEx2 {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
        private_working_set_size: usize,
        shared_commit_usage: u64,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct VmCountersEx {
        peak_virtual_size: usize,
        virtual_size: usize,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct VmCountersEx2 {
        counters_ex: VmCountersEx,
        private_working_set_size: usize,
        shared_commit_usage: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
        fn CloseHandle(object: *mut c_void) -> i32;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCountersEx2,
            cb: u32,
        ) -> i32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(
            process_handle: *mut c_void,
            process_information_class: u32,
            process_information: *mut c_void,
            process_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    /// Queries real Windows `PrivateWorkingSetSize` (Task Manager's per-process RAM column).
    pub(super) fn query_private_working_set_bytes(pid: u32) -> Option<u64> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let _guard = HandleGuard(handle);

        let mut counters_ex2: ProcessMemoryCountersEx2 = unsafe { std::mem::zeroed() };
        counters_ex2.cb = size_of::<ProcessMemoryCountersEx2>() as u32;
        let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut counters_ex2, counters_ex2.cb) };
        if ok != 0 && counters_ex2.private_working_set_size > 0 {
            return Some(counters_ex2.private_working_set_size as u64);
        }

        let mut vm_ex2: VmCountersEx2 = unsafe { std::mem::zeroed() };
        let mut return_len: u32 = 0;
        let status = unsafe {
            NtQueryInformationProcess(
                handle,
                PROCESS_VM_COUNTERS,
                (&mut vm_ex2 as *mut VmCountersEx2).cast::<c_void>(),
                size_of::<VmCountersEx2>() as u32,
                &mut return_len,
            )
        };
        if status >= 0 && vm_ex2.private_working_set_size > 0 {
            return Some(vm_ex2.private_working_set_size as u64);
        }

        None
    }
}

#[cfg(not(windows))]
mod win_mem {
    pub(super) fn query_private_working_set_bytes(_pid: u32) -> Option<u64> {
        None
    }
}

use win_mem::query_private_working_set_bytes;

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

        if force_rediscover || self.tracked_pids.is_empty() {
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

        SystemMetrics {
            timestamp: now_millis(),
            total_cpu_percent: round_tenths(total_cpu.clamp(0.0, 100.0)),
            total_memory_mb: total_mem_kb / 1024,
            gpu_memory_mb: gpu_mem_kb / 1024,
            gpu_cpu_percent: round_tenths(gpu_cpu.clamp(0.0, 100.0)),
            active_tab_count,
            hibernated_tab_count,
            estimated_memory_saved_mb,
            estimated_cpu_saved_percent,
            eco_mode,
            processes,
        }
    }
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_self_process_metrics_without_fabricating_gpu() {
        let mut collector = TelemetryCollector::new();
        let metrics = collector.collect(EcoMode::Eco, 2, 1, 85, 1.8);
        assert_eq!(metrics.active_tab_count, 2);
        assert_eq!(metrics.hibernated_tab_count, 1);
        assert!(!metrics.processes.is_empty());
        assert!(metrics
            .processes
            .iter()
            .any(|p| p.pid == std::process::id() && p.proc_type == "Browser"));
        // Without an actual GPU child process, GPU metrics must be honestly 0
        assert_eq!(metrics.gpu_memory_mb, 0);
        assert_eq!(metrics.gpu_cpu_percent, 0.0);
        assert_eq!(metrics.gpu_process_cpu_percent(), 0.0);
        assert_eq!(metrics.estimated_ram_saved_mb(), 85.0);
        assert!(metrics.total_cpu_percent <= 100.0);
    }

    #[test]
    fn collect_uses_targeted_refresh_when_tracked_pids_exist() {
        let mut collector = TelemetryCollector::new();
        // `new()` seeds `tracked_pids` with `self_pid`; collecting multiple ticks (including tick 10)
        // must NOT populate `sys.processes()` with unrelated OS processes.
        for _ in 0..12 {
            let metrics = collector.collect(EcoMode::Eco, 1, 0, 0, 0.0);
            assert_eq!(metrics.processes.len(), 1);
            assert_eq!(metrics.processes[0].pid, std::process::id());
        }
        assert_eq!(collector.sys.processes().len(), 1);
    }

    #[test]
    fn normalizes_cpu_percent_by_logical_cores_and_clamps() {
        assert_eq!(round_tenths(normalize_cpu_percent(16.0, 16.0)), 1.0);
        assert_eq!(round_tenths(normalize_cpu_percent(14.6, 16.0)), 0.9);
        assert_eq!(normalize_cpu_percent(2000.0, 8.0), 100.0);
        assert_eq!(normalize_cpu_percent(-5.0, 8.0), 0.0);
        assert_eq!(normalize_cpu_percent(f32::NAN, 8.0), 0.0);
        assert_eq!(normalize_cpu_percent(50.0, 0.0), 50.0);
    }

    #[cfg(windows)]
    #[test]
    fn queries_real_windows_private_working_set_for_self() {
        let mut sys = System::new();
        let pid = Pid::from_u32(std::process::id());
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        let total_ws = sys.process(pid).map(|p| p.memory()).unwrap_or(0);
        let pws = query_private_working_set_bytes(std::process::id())
            .expect("Windows should return PrivateWorkingSetSize for current process");
        assert!(pws > 0);
        assert!(pws <= total_ws + 8 * 1024 * 1024);
    }

    #[test]
    fn respects_explicit_role_and_tab_map() {
        let mut collector = TelemetryCollector::new();
        let self_id = std::process::id();
        let mut roles = HashMap::new();
        roles.insert(self_id, ProcessRole::Browser);
        let mut tab_map = HashMap::new();
        tab_map.insert(self_id, ("tab-1".into(), "Aether Docs".into()));
        collector.set_tracked_processes(roles, tab_map);

        let metrics = collector.collect(EcoMode::Balanced, 1, 0, 0, 0.0);
        assert_eq!(metrics.processes.len(), 1);
        assert_eq!(metrics.processes[0].tab_id.as_deref(), Some("tab-1"));
        assert_eq!(
            metrics.processes[0].tab_title.as_deref(),
            Some("Aether Docs")
        );
    }

    #[test]
    fn collect_prunes_exited_pids_from_owned_and_tab_maps() {
        let mut collector = TelemetryCollector::new();
        let dead_pid = u32::MAX - 7;
        collector.register_process(
            dead_pid,
            ProcessRole::Renderer,
            Some(("tab-dead".into(), "Closed Tab".into())),
        );
        assert!(collector.owned_pids.contains_key(&dead_pid));
        assert!(collector.tab_map.contains_key(&dead_pid));

        let _metrics = collector.collect(EcoMode::Balanced, 0, 0, 0, 0.0);
        assert!(!collector.owned_pids.contains_key(&dead_pid));
        assert!(!collector.tab_map.contains_key(&dead_pid));
        assert!(!collector.tracked_pids.contains(&Pid::from_u32(dead_pid)));
    }

    #[test]
    fn evicts_reused_pid_when_start_time_mismatches() {
        let mut collector = TelemetryCollector::new();
        // Discover another live OS process distinct from self_pid
        collector.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let Some((&other_pid, other_proc)) = collector
            .sys
            .processes()
            .iter()
            .find(|(&pid, _)| pid != collector.self_pid)
        else {
            return;
        };
        let other_u32 = other_pid.as_u32();
        let actual_start = other_proc.start_time();

        collector.register_process(
            other_u32,
            ProcessRole::Renderer,
            Some(("tab-reused".into(), "Old Tab".into())),
        );
        assert_eq!(
            collector.tracked_start_times.get(&other_u32).copied(),
            Some(actual_start)
        );

        // Simulate OS PID reuse: recorded start_time differs from actual process start_time
        collector
            .tracked_start_times
            .insert(other_u32, actual_start.wrapping_add(123));
        // Set tick_count = 1 so collect() takes the fast refresh branch and checks start_time
        collector.tick_count = 1;
        let metrics = collector.collect(EcoMode::Balanced, 0, 0, 0, 0.0);
        assert!(!metrics.processes.iter().any(|p| p.pid == other_u32));
        assert!(!collector.owned_pids.contains_key(&other_u32));
        assert!(!collector.tab_map.contains_key(&other_u32));
        assert!(!collector.tracked_start_times.contains_key(&other_u32));
        assert!(!collector.tracked_pids.contains(&other_pid));

        // Also verify rediscover_descendants() evicts reused PIDs
        collector.register_process(
            other_u32,
            ProcessRole::Renderer,
            Some(("tab-reused-2".into(), "Old Tab 2".into())),
        );
        collector
            .tracked_start_times
            .insert(other_u32, actual_start.wrapping_add(456));
        collector.rediscover_descendants();
        assert!(!collector.owned_pids.contains_key(&other_u32));
        assert!(!collector.tab_map.contains_key(&other_u32));
    }
}
