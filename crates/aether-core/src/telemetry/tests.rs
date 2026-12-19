use super::pdh_parse::{
    aggregate_pdh_gpu_samples_utf16, aggregate_pdh_vram_samples_mb_utf16,
    parse_pdh_gpu_engine_type_utf16, parse_pdh_pid_utf16,
};
#[cfg(windows)]
use super::win_gpu::cached_dxgi_adapter_name;
#[cfg(windows)]
use super::win_mem::query_private_working_set_bytes;
use super::{normalize_cpu_percent, round_tenths, ProcessRole, TelemetryCollector};
use crate::models::EcoMode;
use std::collections::{HashMap, HashSet};
#[cfg(windows)]
use sysinfo::System;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate};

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

#[test]
fn parses_and_aggregates_pdh_gpu_engine_and_vram_samples_from_utf16_strictly_by_pid() {
    let w = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };

    assert_eq!(
        parse_pdh_pid_utf16(&w(
            "pid_12345_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D"
        )),
        Some(12345)
    );
    assert_eq!(
        parse_pdh_pid_utf16(&w("pid_9876_luid_0x00000000_0x00016497_phys_0")),
        Some(9876)
    );
    assert_eq!(
        String::from_utf16_lossy(parse_pdh_gpu_engine_type_utf16(&w(
            "pid_12345_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_VideoDecode"
        ))),
        "VideoDecode"
    );
    assert_eq!(
        String::from_utf16_lossy(parse_pdh_gpu_engine_type_utf16(&w("pid_12345_no_suffix"))),
        "3D"
    );
    assert_eq!(parse_pdh_pid_utf16(&w("other_123")), None);
    assert_eq!(parse_pdh_pid_utf16(&w("pid_abc_engtype_3D")), None);
    assert_eq!(parse_pdh_pid_utf16(&w("pid__engtype_3D")), None);
    assert_eq!(parse_pdh_pid_utf16(&w("pid_999999999999999_phys_0")), None);

    let mut tracked = HashSet::new();
    tracked.insert(100);
    tracked.insert(200);

    let engine_raw: Vec<(Vec<u16>, f64)> = vec![
        (w("pid_100_luid_0_phys_0_eng_0_engtype_3D"), 14.24),
        (w("pid_200_luid_0_phys_0_eng_0_engtype_3D"), 8.51),
        (w("pid_100_luid_0_phys_0_eng_1_engtype_VideoDecode"), 5.0),
        (w("pid_999_luid_0_phys_0_eng_0_engtype_3D"), 99.0),
        (w("pid_100_luid_0_phys_0_eng_2_engtype_Copy"), f64::NAN),
        (w("pid_100_luid_0_phys_0_eng_3_engtype_Copy"), -3.0),
    ];
    // 3D engine sums tracked PIDs (14.24 + 8.51 = 22.75 -> 22.8%), ignoring untracked PID 999
    assert_eq!(
        aggregate_pdh_gpu_samples_utf16(
            &tracked,
            engine_raw.iter().map(|(k, v)| (k.as_slice(), *v))
        ),
        22.8
    );

    let clamp_raw = [
        (w("pid_100_engtype_Compute"), 70.0),
        (w("pid_200_engtype_Compute"), 50.0),
    ];
    assert_eq!(
        aggregate_pdh_gpu_samples_utf16(
            &tracked,
            clamp_raw.iter().map(|(k, v)| (k.as_slice(), *v))
        ),
        100.0
    );

    // PDH Dedicated VRAM sums across tracked PIDs & multiple GPU LUIDs, ignoring untracked PIDs
    let mib = 1024.0 * 1024.0;
    let vram_raw = [
        (w("pid_100_luid_0x0_0x1_phys_0"), 128.5 * mib),
        (w("pid_200_luid_0x0_0x2_phys_0"), 64.25 * mib),
        (w("pid_999_luid_0x0_0x1_phys_0"), 4096.0 * mib),
        (w("pid_100_luid_0x0_0x3_phys_0"), f64::NAN),
        (w("pid_100_luid_0x0_0x4_phys_0"), -50.0),
    ];
    // 128.5 + 64.25 = 192.75 -> rounds to 192.8 MiB
    assert_eq!(
        aggregate_pdh_vram_samples_mb_utf16(
            &tracked,
            vram_raw.iter().map(|(k, v)| (k.as_slice(), *v))
        ),
        192.8
    );
}

#[cfg(windows)]
#[test]
fn cached_dxgi_adapter_and_pdh_gpu_monitor_query_gracefully_without_panicking() {
    let adapter1 = cached_dxgi_adapter_name();
    let adapter2 = cached_dxgi_adapter_name();
    assert_eq!(adapter1, adapter2);

    let mut collector = TelemetryCollector::new();
    let gpu1 = collector.collect_gpu_telemetry();
    let gpu2 = collector.collect_gpu_telemetry();
    assert!(gpu1.gpu_memory_mb.is_finite() && gpu1.gpu_memory_mb >= 0.0);
    assert!(gpu2.gpu_usage_pct.is_finite() && (0.0..=100.0).contains(&gpu2.gpu_usage_pct));
    assert_eq!(gpu1.gpu_adapter_name, adapter1);
    assert_eq!(gpu2.gpu_adapter_name, adapter2);
}
