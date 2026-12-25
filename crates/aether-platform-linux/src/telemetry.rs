use crate::backdrop::{detect_linux_display_from_env, LinuxDisplaySession};
use aether_platform::{
    GpuTelemetry, OsInfo, OsKind, PlatformError, PlatformTelemetry, SystemMemoryStats,
};
use std::collections::BTreeMap;

/// Parsed `/proc/<pid>/smaps_rollup` memory counters (in KiB).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SmapsRollup {
    pub rss_kb: u64,
    pub pss_kb: u64,
    pub pss_anon_kb: u64,
    pub pss_file_kb: u64,
    pub pss_shmem_kb: u64,
    pub shared_clean_kb: u64,
    pub shared_dirty_kb: u64,
    pub private_clean_kb: u64,
    pub private_dirty_kb: u64,
    pub swap_kb: u64,
    pub swap_pss_kb: u64,
}

/// Parses Linux `/proc/<pid>/smaps_rollup` into [`SmapsRollup`].
pub fn parse_smaps_rollup(input: &str) -> Result<SmapsRollup, PlatformError> {
    let mut out = SmapsRollup::default();
    let mut saw_any_field = false;

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        // Skip header line like `55b3c4d00000-7ffd12340000 ---p 00000000 00:00 0 [rollup]`
        if !matches!(
            key,
            "Rss"
                | "Pss"
                | "Pss_Anon"
                | "Pss_File"
                | "Pss_Shmem"
                | "Shared_Clean"
                | "Shared_Dirty"
                | "Private_Clean"
                | "Private_Dirty"
                | "Swap"
                | "SwapPss"
        ) {
            continue;
        }

        let kb = parse_proc_kb_value(rest, key)?;
        saw_any_field = true;
        match key {
            "Rss" => out.rss_kb = kb,
            "Pss" => out.pss_kb = kb,
            "Pss_Anon" => out.pss_anon_kb = kb,
            "Pss_File" => out.pss_file_kb = kb,
            "Pss_Shmem" => out.pss_shmem_kb = kb,
            "Shared_Clean" => out.shared_clean_kb = kb,
            "Shared_Dirty" => out.shared_dirty_kb = kb,
            "Private_Clean" => out.private_clean_kb = kb,
            "Private_Dirty" => out.private_dirty_kb = kb,
            "Swap" => out.swap_kb = kb,
            "SwapPss" => out.swap_pss_kb = kb,
            _ => {}
        }
    }

    if !saw_any_field {
        return Err(PlatformError::InvalidInput(
            "no smaps_rollup counters found".to_string(),
        ));
    }
    Ok(out)
}

fn parse_proc_kb_value(rest: &str, field: &str) -> Result<u64, PlatformError> {
    let mut parts = rest.split_whitespace();
    let num_str = parts
        .next()
        .ok_or_else(|| PlatformError::InvalidInput(format!("missing numeric value for {field}")))?;
    let val = num_str.parse::<u64>().map_err(|e| {
        PlatformError::InvalidInput(format!("invalid integer '{num_str}' for {field}: {e}"))
    })?;
    let unit = parts.next().unwrap_or("kB");
    match unit {
        "kB" | "KiB" => Ok(val),
        "B" => Ok(val / 1024),
        "MB" | "MiB" => Ok(val.saturating_mul(1024)),
        other => Err(PlatformError::InvalidInput(format!(
            "unsupported unit '{other}' for {field}"
        ))),
    }
}

/// Parses `/proc/meminfo` and returns `(total_ram_mb, available_ram_mb)`.
pub fn parse_proc_meminfo(input: &str) -> Result<(u64, u64), PlatformError> {
    let mut mem_total_kb: Option<u64> = None;
    let mut mem_avail_kb: Option<u64> = None;
    let mut mem_free_kb: u64 = 0;
    let mut buffers_kb: u64 = 0;
    let mut cached_kb: u64 = 0;

    for raw_line in input.lines() {
        let Some((key, rest)) = raw_line.trim().split_once(':') else {
            continue;
        };
        match key.trim() {
            "MemTotal" => mem_total_kb = Some(parse_proc_kb_value(rest, "MemTotal")?),
            "MemAvailable" => mem_avail_kb = Some(parse_proc_kb_value(rest, "MemAvailable")?),
            "MemFree" => mem_free_kb = parse_proc_kb_value(rest, "MemFree")?,
            "Buffers" => buffers_kb = parse_proc_kb_value(rest, "Buffers")?,
            "Cached" => cached_kb = parse_proc_kb_value(rest, "Cached")?,
            _ => {}
        }
    }

    let total_kb = mem_total_kb
        .ok_or_else(|| PlatformError::InvalidInput("MemTotal missing in /proc/meminfo".into()))?;
    let avail_kb = mem_avail_kb.unwrap_or_else(|| {
        mem_free_kb
            .saturating_add(buffers_kb)
            .saturating_add(cached_kb)
    });
    Ok((total_kb / 1024, avail_kb / 1024))
}

/// Parsed Linux DRM `/proc/<pid>/fdinfo/<fd>` GPU client snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrmFdinfo {
    pub driver: Option<String>,
    pub pdev: Option<String>,
    pub client_id: Option<u64>,
    pub vram_bytes: u64,
    pub gtt_bytes: u64,
    pub engine_ns: BTreeMap<String, u64>,
}

/// Parses Linux DRM `fdinfo` counters (supporting `amdgpu`, `i915`, `xe`, `nouveau`, `panfrost`).
pub fn parse_drm_fdinfo(input: &str) -> Result<DrmFdinfo, PlatformError> {
    let mut out = DrmFdinfo::default();
    let mut saw_drm_key = false;

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        let val = raw_val.trim();

        if !key.starts_with("drm-") {
            continue;
        }
        saw_drm_key = true;

        if key == "drm-driver" {
            out.driver = Some(val.to_string());
        } else if key == "drm-pdev" {
            out.pdev = Some(val.to_string());
        } else if key == "drm-client-id" {
            let cid = val.parse::<u64>().map_err(|e| {
                PlatformError::InvalidInput(format!("invalid drm-client-id '{val}': {e}"))
            })?;
            out.client_id = Some(cid);
        } else if key == "drm-memory-vram" || key == "drm-resident-vram" {
            // Prefer explicit resident/memory VRAM; take max if both appear.
            let bytes = parse_drm_size_bytes(val, key)?;
            out.vram_bytes = out.vram_bytes.max(bytes);
        } else if key == "drm-memory-gtt" || key == "drm-resident-gtt" {
            let bytes = parse_drm_size_bytes(val, key)?;
            out.gtt_bytes = out.gtt_bytes.max(bytes);
        } else if let Some(engine) = key.strip_prefix("drm-engine-") {
            // Ignore capacity lines like `drm-engine-capacity-gfx`
            if !engine.starts_with("capacity-") {
                let ns = parse_drm_ns(val, key)?;
                out.engine_ns
                    .entry(engine.to_string())
                    .and_modify(|e| *e = (*e).saturating_add(ns))
                    .or_insert(ns);
            }
        }
    }

    if !saw_drm_key {
        return Err(PlatformError::InvalidInput(
            "no drm-* fields found in fdinfo".to_string(),
        ));
    }
    Ok(out)
}

fn parse_drm_size_bytes(raw: &str, key: &str) -> Result<u64, PlatformError> {
    let mut parts = raw.split_whitespace();
    let num_str = parts
        .next()
        .ok_or_else(|| PlatformError::InvalidInput(format!("missing size for {key}")))?;
    let val = num_str.parse::<u64>().map_err(|e| {
        PlatformError::InvalidInput(format!("invalid integer '{num_str}' for {key}: {e}"))
    })?;
    let unit = parts.next().unwrap_or("B");
    match unit {
        "B" => Ok(val),
        "KiB" | "kB" => Ok(val.saturating_mul(1024)),
        "KB" => Ok(val.saturating_mul(1000)),
        "MiB" => Ok(val.saturating_mul(1024 * 1024)),
        "MB" => Ok(val.saturating_mul(1_000_000)),
        "GiB" => Ok(val.saturating_mul(1024 * 1024 * 1024)),
        "GB" => Ok(val.saturating_mul(1_000_000_000)),
        other => Err(PlatformError::InvalidInput(format!(
            "unsupported DRM size unit '{other}' for {key}"
        ))),
    }
}

fn parse_drm_ns(raw: &str, key: &str) -> Result<u64, PlatformError> {
    let mut parts = raw.split_whitespace();
    let num_str = parts
        .next()
        .ok_or_else(|| PlatformError::InvalidInput(format!("missing ns value for {key}")))?;
    let val = num_str.parse::<u64>().map_err(|e| {
        PlatformError::InvalidInput(format!("invalid integer '{num_str}' for {key}: {e}"))
    })?;
    let unit = parts.next().unwrap_or("ns");
    match unit {
        "ns" => Ok(val),
        "us" => Ok(val.saturating_mul(1_000)),
        "ms" => Ok(val.saturating_mul(1_000_000)),
        other => Err(PlatformError::InvalidInput(format!(
            "unsupported DRM time unit '{other}' for {key}"
        ))),
    }
}

/// Computes peak GPU engine busy percentage (`0.0..=100.0`) between two [`DrmFdinfo`] samples
/// separated by `elapsed_ns` wall-clock nanoseconds.
pub fn compute_drm_gpu_busy_percent(prev: &DrmFdinfo, curr: &DrmFdinfo, elapsed_ns: u64) -> f64 {
    if elapsed_ns == 0 {
        return 0.0;
    }
    let mut max_pct = 0.0_f64;
    for (engine, &curr_ns) in &curr.engine_ns {
        let prev_ns = prev.engine_ns.get(engine).copied().unwrap_or(0);
        let delta_ns = curr_ns.saturating_sub(prev_ns);
        let pct = ((delta_ns as f64) / (elapsed_ns as f64) * 100.0).clamp(0.0, 100.0);
        if pct > max_pct {
            max_pct = pct;
        }
    }
    (max_pct * 10.0).round() / 10.0
}

/// Parses `/etc/os-release` `PRETTY_NAME` or `VERSION_ID` into a clean Linux version string.
pub fn parse_os_release_version(input: &str) -> Option<String> {
    let mut pretty: Option<String> = None;
    let mut version_id: Option<String> = None;
    for raw_line in input.lines() {
        let line = raw_line.trim();
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let cleaned = v.trim().trim_matches('"').trim_matches('\'').to_string();
        if cleaned.is_empty() {
            continue;
        }
        match k.trim() {
            "PRETTY_NAME" => pretty = Some(cleaned),
            "VERSION_ID" => version_id = Some(cleaned),
            _ => {}
        }
    }
    pretty.or(version_id)
}

/// Maps common Linux PCI GPU vendor IDs (`0x1002`, `0x8086`, `0x10DE`) from DRM driver name.
pub fn vendor_id_for_drm_driver(driver: &str) -> u32 {
    match driver.trim().to_ascii_lowercase().as_str() {
        "amdgpu" | "radeon" => 0x1002,
        "i915" | "xe" => 0x8086,
        "nvidia" | "nouveau" => 0x10DE,
        _ => 0,
    }
}

/// Linux [`PlatformTelemetry`] backed by `/proc/<pid>/smaps_rollup`, `/proc/meminfo`,
/// DRM `fdinfo`, and `/etc/os-release`.
#[derive(Debug, Default, Clone)]
pub struct LinuxTelemetry;

impl LinuxTelemetry {
    /// Creates a new [`LinuxTelemetry`] collector.
    pub fn new() -> Self {
        Self
    }
}

impl PlatformTelemetry for LinuxTelemetry {
    fn os_info(&self) -> OsInfo {
        let session_env = std::env::var("XDG_SESSION_TYPE").ok();
        let wayland_env = std::env::var("WAYLAND_DISPLAY").ok();
        let display_env = std::env::var("DISPLAY").ok();
        let desktop_env = std::env::var("XDG_CURRENT_DESKTOP").ok();
        let (session, _) = detect_linux_display_from_env(
            session_env.as_deref(),
            wayland_env.as_deref(),
            display_env.as_deref(),
            desktop_env.as_deref(),
        );

        #[cfg(target_os = "linux")]
        let os_version = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|s| parse_os_release_version(&s))
            .unwrap_or_else(|| "Linux".to_string());
        #[cfg(not(target_os = "linux"))]
        let os_version = "Linux".to_string();

        OsInfo {
            os_kind: OsKind::Linux,
            os_version,
            arch: std::env::consts::ARCH.to_string(),
            is_wayland: session == LinuxDisplaySession::Wayland,
        }
    }

    fn gpu_telemetry(&self) -> Result<GpuTelemetry, PlatformError> {
        #[cfg(target_os = "linux")]
        {
            let fdinfo_dir = format!("/proc/{}/fdinfo", std::process::id());
            let mut best: Option<GpuTelemetry> = None;
            if let Ok(entries) = std::fs::read_dir(&fdinfo_dir) {
                for entry in entries.flatten() {
                    if let Ok(content) = std::fs::read_to_string(entry.path()) {
                        if let Ok(parsed) = parse_drm_fdinfo(&content) {
                            let driver = parsed.driver.clone().unwrap_or_else(|| "drm".to_string());
                            let vendor_id = vendor_id_for_drm_driver(&driver);
                            let candidate = GpuTelemetry {
                                adapter_name: format!("DRM ({driver})"),
                                vendor_id,
                                // DRM fdinfo reports per-client VRAM allocation, not adapter total.
                                vram_used_mb: parsed.vram_bytes / (1024 * 1024),
                                vram_total_mb: 0,
                                hardware_accelerated: vendor_id != 0,
                                zero_copy_scanout_active: false,
                                // DRM fdinfo reports the driver name, not a driver version string.
                                driver_version: None,
                            };
                            let replace = best.as_ref().is_none_or(|prev| {
                                candidate.vram_used_mb > prev.vram_used_mb
                                    || (candidate.vram_used_mb == prev.vram_used_mb
                                        && prev.vendor_id == 0
                                        && candidate.vendor_id != 0)
                            });
                            if replace {
                                best = Some(candidate);
                            }
                        }
                    }
                }
            }
            if let Some(found) = best {
                return Ok(found);
            }
            Err(PlatformError::Unsupported(
                "no DRM fdinfo entries found for current process".to_string(),
            ))
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(PlatformError::Unsupported(
                "DRM fdinfo telemetry is only available on Linux".to_string(),
            ))
        }
    }

    fn memory_stats(&self) -> Result<SystemMemoryStats, PlatformError> {
        #[cfg(target_os = "linux")]
        {
            let meminfo = std::fs::read_to_string("/proc/meminfo")
                .map_err(|e| PlatformError::Internal(format!("read /proc/meminfo: {e}")))?;
            let (total_ram_mb, available_ram_mb) = parse_proc_meminfo(&meminfo)?;
            let smaps_path = format!("/proc/{}/smaps_rollup", std::process::id());
            let smaps = std::fs::read_to_string(&smaps_path)
                .map_err(|e| PlatformError::Internal(format!("read {smaps_path}: {e}")))?;
            let parsed = parse_smaps_rollup(&smaps)?;
            let (process_rss_mb, process_private_mb) =
                (parsed.rss_kb / 1024, parsed.pss_kb / 1024);
            Ok(SystemMemoryStats {
                total_ram_mb,
                available_ram_mb,
                process_rss_mb,
                process_private_mb,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(PlatformError::Unsupported(
                "/proc/meminfo and smaps_rollup are only available on Linux".to_string(),
            ))
        }
    }
}
