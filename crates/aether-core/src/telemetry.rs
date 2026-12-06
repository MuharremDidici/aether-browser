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

/// Real OS-level CPU% & RAM telemetry via `sysinfo`.
/// Scoped STRICTLY to Aether's own PID tree and explicitly registered WebView2 PIDs
/// so external apps' `msedgewebview2` processes (Teams, Outlook, Widgets) are NEVER included,
/// and GPU stats are reported honestly from real GPU processes (never fabricated).
pub struct TelemetryCollector {
    sys: System,
    self_pid: Pid,
    owned_pids: HashMap<u32, ProcessRole>,
    tab_map: HashMap<u32, (String, String)>,
    tracked_pids: Vec<Pid>,
    tick_count: u64,
}

impl TelemetryCollector {
    /// Lightweight constructor: zero full-OS process scan on startup!
    pub fn new() -> Self {
        let sys = System::new();
        let self_pid = Pid::from_u32(std::process::id());
        Self {
            sys,
            self_pid,
            owned_pids: HashMap::new(),
            tab_map: HashMap::new(),
            tracked_pids: vec![self_pid],
            tick_count: 0,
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
        if !self.tracked_pids.contains(&p) {
            self.tracked_pids.push(p);
        }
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

        let mut roots: HashSet<Pid> = HashSet::new();
        roots.insert(self.self_pid);
        for &pid in self.owned_pids.keys() {
            roots.insert(Pid::from_u32(pid));
        }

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

    pub fn collect(
        &mut self,
        eco_mode: EcoMode,
        active_tab_count: usize,
        hibernated_tab_count: usize,
        estimated_memory_saved_mb: u64,
        estimated_cpu_saved_percent: f32,
    ) -> SystemMetrics {
        self.tick_count = self.tick_count.wrapping_add(1);

        // Continuously rediscover transitive child processes (e.g. newly spawned GPU/utility
        // or sub-frame renderer processes) on first tick and every 10 ticks, while preserving
        // any explicitly registered WebView2 PIDs/roles.
        if self.tick_count == 1 || self.tick_count.is_multiple_of(10) {
            self.rediscover_descendants();
        } else {
            if self.tracked_pids.is_empty() {
                self.tracked_pids.push(self.self_pid);
            }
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

        for &pid in &self.tracked_pids {
            let Some(proc_) = self.sys.process(pid) else {
                continue;
            };
            let name = proc_.name().to_string_lossy().to_string();
            let role = self.classify_role(pid, proc_.cmd());

            let cpu = (proc_.cpu_usage() * 10.0).round() / 10.0;
            let mem_kb = proc_.memory() / 1024;

            total_cpu += cpu;
            total_mem_kb += mem_kb;
            if role == ProcessRole::Gpu {
                gpu_mem_kb += mem_kb;
                gpu_cpu += cpu;
            }

            let (tab_id, tab_title) = self
                .tab_map
                .get(&pid.as_u32())
                .map(|(id, title)| (Some(id.clone()), Some(title.clone())))
                .unwrap_or((None, None));

            processes.push(ProcessMetric {
                pid: pid.as_u32(),
                proc_type: role.as_str().into(),
                name,
                cpu_percent: cpu,
                memory_kb: mem_kb,
                tab_id,
                tab_title,
            });
        }

        processes.sort_by_key(|p| Reverse(p.memory_kb));

        SystemMetrics {
            timestamp: now_millis(),
            total_cpu_percent: (total_cpu * 10.0).round() / 10.0,
            total_memory_mb: total_mem_kb / 1024,
            gpu_memory_mb: gpu_mem_kb / 1024,
            gpu_cpu_percent: (gpu_cpu * 10.0).round() / 10.0,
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
        assert_eq!(metrics.processes[0].tab_title.as_deref(), Some("Aether Docs"));
    }
}
