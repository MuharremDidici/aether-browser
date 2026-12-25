use aether_platform::{MemoryPressure, PlatformError, PlatformResourceGovernor, ProcessQosTier};
use std::collections::HashMap;
use std::sync::Mutex;

/// Single line of Linux PSI (`/proc/pressure/memory`) metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PsiMetric {
    pub avg10: f64,
    pub avg60: f64,
    pub avg300: f64,
    pub total_us: u64,
}

/// Parsed `/proc/pressure/memory` PSI snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryPsi {
    pub some: PsiMetric,
    pub full: Option<PsiMetric>,
}

/// Parses Linux kernel `/proc/pressure/memory` PSI content.
///
/// Expected format:
/// ```text
/// some avg10=0.00 avg60=0.00 avg300=0.00 total=12345
/// full avg10=0.00 avg60=0.00 avg300=0.00 total=0
/// ```
pub fn parse_proc_pressure_memory(input: &str) -> Result<MemoryPsi, PlatformError> {
    let mut some: Option<PsiMetric> = None;
    let mut full: Option<PsiMetric> = None;

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(kind) = parts.next() else {
            continue;
        };
        if kind != "some" && kind != "full" {
            continue;
        }

        let mut avg10 = None;
        let mut avg60 = None;
        let mut avg300 = None;
        let mut total_us = None;

        for token in parts {
            let Some((key, val)) = token.split_once('=') else {
                return Err(PlatformError::InvalidInput(format!(
                    "malformed PSI token '{token}'"
                )));
            };
            match key {
                "avg10" => {
                    avg10 = Some(parse_finite_f64(val, "avg10")?);
                }
                "avg60" => {
                    avg60 = Some(parse_finite_f64(val, "avg60")?);
                }
                "avg300" => {
                    avg300 = Some(parse_finite_f64(val, "avg300")?);
                }
                "total" => {
                    total_us = Some(val.parse::<u64>().map_err(|e| {
                        PlatformError::InvalidInput(format!("invalid PSI total '{val}': {e}"))
                    })?);
                }
                _ => {}
            }
        }

        let metric = PsiMetric {
            avg10: avg10
                .ok_or_else(|| PlatformError::InvalidInput("missing PSI avg10".to_string()))?,
            avg60: avg60
                .ok_or_else(|| PlatformError::InvalidInput("missing PSI avg60".to_string()))?,
            avg300: avg300
                .ok_or_else(|| PlatformError::InvalidInput("missing PSI avg300".to_string()))?,
            total_us: total_us
                .ok_or_else(|| PlatformError::InvalidInput("missing PSI total".to_string()))?,
        };
        match kind {
            "some" => some = Some(metric),
            "full" => full = Some(metric),
            _ => {}
        }
    }

    Ok(MemoryPsi {
        some: some
            .ok_or_else(|| PlatformError::InvalidInput("missing 'some' PSI line".to_string()))?,
        full,
    })
}

fn parse_finite_f64(raw: &str, field: &str) -> Result<f64, PlatformError> {
    let parsed: f64 = raw
        .parse()
        .map_err(|e| PlatformError::InvalidInput(format!("invalid PSI {field} '{raw}': {e}")))?;
    if !parsed.is_finite() || parsed < 0.0 {
        return Err(PlatformError::InvalidInput(format!(
            "non-finite or negative PSI {field} '{raw}'"
        )));
    }
    Ok(parsed)
}

/// Maps parsed [`MemoryPsi`] pressure ratios to [`MemoryPressure`].
pub fn classify_psi_memory_pressure(psi: &MemoryPsi) -> MemoryPressure {
    let full_avg10 = psi.full.map_or(0.0, |f| f.avg10);
    let full_avg60 = psi.full.map_or(0.0, |f| f.avg60);
    if full_avg10 >= 5.0 || psi.some.avg10 >= 25.0 || full_avg60 >= 2.0 {
        MemoryPressure::Critical
    } else if psi.some.avg10 >= 5.0 || psi.some.avg60 >= 2.0 || full_avg10 >= 0.5 {
        MemoryPressure::Moderate
    } else {
        MemoryPressure::Normal
    }
}

/// Specification for launching or constraining a process under `systemd-run --user --scope`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemdScopeSpec {
    pub unit_name: String,
    pub slice: Option<String>,
    pub cpu_quota_percent: Option<u32>,
    pub cpu_weight: Option<u32>,
    pub memory_high_mb: Option<u64>,
    pub memory_max_mb: Option<u64>,
    pub command: Vec<String>,
}

/// Builds `systemd-run --user --scope` CLI arguments for cgroups v2 CPU/Memory governance.
pub fn build_systemd_scope_args(spec: &SystemdScopeSpec) -> Result<Vec<String>, PlatformError> {
    if spec.unit_name.trim().is_empty() {
        return Err(PlatformError::InvalidInput(
            "systemd unit_name cannot be empty".to_string(),
        ));
    }
    if spec.command.is_empty() {
        return Err(PlatformError::InvalidInput(
            "systemd-run command cannot be empty".to_string(),
        ));
    }
    if let (Some(high), Some(max)) = (spec.memory_high_mb, spec.memory_max_mb) {
        if high > max {
            return Err(PlatformError::InvalidInput(format!(
                "MemoryHigh ({high}M) cannot exceed MemoryMax ({max}M)"
            )));
        }
    }

    let mut args = vec![
        "--user".to_string(),
        "--scope".to_string(),
        "--unit".to_string(),
        spec.unit_name.clone(),
    ];

    if let Some(ref slice) = spec.slice {
        if !slice.trim().is_empty() {
            args.push("--slice".to_string());
            args.push(slice.clone());
        }
    }
    if let Some(quota) = spec.cpu_quota_percent {
        let clamped = quota.clamp(1, 10000);
        args.push("-p".to_string());
        args.push(format!("CPUQuota={clamped}%"));
    }
    if let Some(weight) = spec.cpu_weight {
        let clamped = weight.clamp(1, 10000);
        args.push("-p".to_string());
        args.push(format!("CPUWeight={clamped}"));
    }
    if let Some(mem_high) = spec.memory_high_mb {
        args.push("-p".to_string());
        args.push(format!("MemoryHigh={mem_high}M"));
    }
    if let Some(mem_max) = spec.memory_max_mb {
        args.push("-p".to_string());
        args.push(format!("MemoryMax={mem_max}M"));
    }

    args.push("--".to_string());
    args.extend(spec.command.iter().cloned());
    Ok(args)
}

/// Maps [`ProcessQosTier`] to `(CPUWeight, Option<CPUQuota%>)` for cgroups v2 / `systemd-run`.
pub const fn qos_to_systemd_cpu_policy(tier: ProcessQosTier) -> (u32, Option<u32>) {
    match tier {
        ProcessQosTier::Interactive => (200, None),
        ProcessQosTier::Normal => (100, None),
        ProcessQosTier::Eco => (25, Some(50)),
        ProcessQosTier::Suspended => (1, Some(5)),
    }
}

/// Linux [`PlatformResourceGovernor`] combining cgroups v2 `systemd-run --user --scope`
/// command construction and `/proc/pressure/memory` PSI monitoring.
#[derive(Debug, Default)]
pub struct LinuxResourceGovernor {
    qos_tiers: Mutex<HashMap<u32, ProcessQosTier>>,
    memory_limits_mb: Mutex<HashMap<u32, u64>>,
    psi_override: Mutex<Option<String>>,
}

impl LinuxResourceGovernor {
    /// Creates a new [`LinuxResourceGovernor`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Injects synthetic `/proc/pressure/memory` content for deterministic tests.
    pub fn set_psi_sample_for_test(&self, psi_text: impl Into<String>) {
        if let Ok(mut guard) = self.psi_override.lock() {
            *guard = Some(psi_text.into());
        }
    }

    /// Records a desired QoS tier for `systemd-run --user --scope` argument planning.
    /// Does not modify any live process.
    pub fn record_planned_qos(&self, pid: u32, tier: ProcessQosTier) -> Result<(), PlatformError> {
        if pid == 0 {
            return Err(PlatformError::InvalidInput("pid cannot be 0".to_string()));
        }
        let mut guard = self
            .qos_tiers
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        guard.insert(pid, tier);
        Ok(())
    }

    /// Records a desired memory limit (MiB) for `systemd-run --user --scope` argument planning.
    /// Does not modify any live process.
    pub fn record_planned_memory_limit_mb(
        &self,
        pid: u32,
        limit_mb: u64,
    ) -> Result<(), PlatformError> {
        if pid == 0 || limit_mb == 0 {
            return Err(PlatformError::InvalidInput(
                "pid and limit_mb must be positive".to_string(),
            ));
        }
        let mut guard = self
            .memory_limits_mb
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        guard.insert(pid, limit_mb);
        Ok(())
    }

    /// Returns the planned `systemd-run --user --scope` arguments for `pid` using the
    /// currently assigned QoS tier and memory limit.
    pub fn planned_systemd_scope_args(
        &self,
        pid: u32,
        command: Vec<String>,
    ) -> Result<Vec<String>, PlatformError> {
        let tier = self
            .qos_tiers
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .get(&pid)
            .copied()
            .unwrap_or(ProcessQosTier::Normal);
        let mem_mb = self
            .memory_limits_mb
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .get(&pid)
            .copied();
        let (cpu_weight, cpu_quota_percent) = qos_to_systemd_cpu_policy(tier);
        let spec = SystemdScopeSpec {
            unit_name: format!("aether-tab-{pid}.scope"),
            slice: Some("app-aether.slice".to_string()),
            cpu_quota_percent,
            cpu_weight: Some(cpu_weight),
            memory_high_mb: mem_mb,
            memory_max_mb: mem_mb.map(|m| m.saturating_add(m / 4)),
            command,
        };
        build_systemd_scope_args(&spec)
    }
}

impl PlatformResourceGovernor for LinuxResourceGovernor {
    fn set_process_qos(&self, pid: u32, _tier: ProcessQosTier) -> Result<(), PlatformError> {
        if pid == 0 {
            return Err(PlatformError::InvalidInput("pid cannot be 0".to_string()));
        }
        Err(PlatformError::Unsupported(
            "live Linux cgroups v2/systemd QoS enforcement is not implemented; use record_planned_qos() and planned_systemd_scope_args() for planning".to_string(),
        ))
    }

    fn trim_working_set(&self, pid: u32) -> Result<(), PlatformError> {
        if pid == 0 {
            return Err(PlatformError::InvalidInput("pid cannot be 0".to_string()));
        }
        Err(PlatformError::Unsupported(
            "cross-process Linux working-set trim is not implemented; apply cgroup MemoryHigh instead".to_string(),
        ))
    }

    fn apply_memory_limit_mb(&self, pid: u32, limit_mb: u64) -> Result<(), PlatformError> {
        if pid == 0 || limit_mb == 0 {
            return Err(PlatformError::InvalidInput(
                "pid and limit_mb must be positive".to_string(),
            ));
        }
        Err(PlatformError::Unsupported(
            "live Linux cgroups v2 MemoryHigh/MemoryMax enforcement is not implemented; use record_planned_memory_limit_mb() and planned_systemd_scope_args() for planning".to_string(),
        ))
    }

    fn memory_pressure(&self) -> Result<MemoryPressure, PlatformError> {
        if let Some(sample) = self
            .psi_override
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .clone()
        {
            let psi = parse_proc_pressure_memory(&sample)?;
            return Ok(classify_psi_memory_pressure(&psi));
        }

        #[cfg(target_os = "linux")]
        {
            if let Ok(content) = std::fs::read_to_string("/proc/pressure/memory") {
                let psi = parse_proc_pressure_memory(&content)?;
                return Ok(classify_psi_memory_pressure(&psi));
            }
            if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
                let (total_mb, avail_mb) = crate::telemetry::parse_proc_meminfo(&meminfo)?;
                if let Some(avail_pct) = avail_mb.saturating_mul(100).checked_div(total_mb) {
                    return Ok(if avail_pct <= 8 {
                        MemoryPressure::Critical
                    } else if avail_pct <= 20 {
                        MemoryPressure::Moderate
                    } else {
                        MemoryPressure::Normal
                    });
                }
            }
            Err(PlatformError::Unsupported(
                "neither /proc/pressure/memory nor /proc/meminfo is readable".to_string(),
            ))
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(PlatformError::Unsupported(
                "/proc/pressure/memory is only available on Linux".to_string(),
            ))
        }
    }
}
