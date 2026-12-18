use crate::models::{now_millis, EcoMode, GpuTelemetry, ProcessMetric, SystemMetrics};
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
    pdh_gpu: win_gpu::PdhGpuMonitor,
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
                // SAFETY: `self.0` is a valid Win32 process handle returned by `OpenProcess`
                // and owned exclusively by this guard.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    #[repr(C)]
    struct ProcessMemoryCountersEx2 {
        cb: u32,
        _page_fault_count: u32,
        _peak_working_set_size: usize,
        _working_set_size: usize,
        _quota_peak_paged_pool_usage: usize,
        _quota_paged_pool_usage: usize,
        _quota_peak_non_paged_pool_usage: usize,
        _quota_non_paged_pool_usage: usize,
        _pagefile_usage: usize,
        _peak_pagefile_usage: usize,
        _private_usage: usize,
        private_working_set_size: usize,
        _shared_commit_usage: u64,
    }

    #[repr(C)]
    struct VmCountersEx {
        _peak_virtual_size: usize,
        _virtual_size: usize,
        _page_fault_count: u32,
        _peak_working_set_size: usize,
        _working_set_size: usize,
        _quota_peak_paged_pool_usage: usize,
        _quota_paged_pool_usage: usize,
        _quota_peak_non_paged_pool_usage: usize,
        _quota_non_paged_pool_usage: usize,
        _pagefile_usage: usize,
        _peak_pagefile_usage: usize,
        _private_usage: usize,
    }

    #[repr(C)]
    struct VmCountersEx2 {
        _counters_ex: VmCountersEx,
        private_working_set_size: usize,
        _shared_commit_usage: u64,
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
        // SAFETY: `OpenProcess` with `PROCESS_QUERY_LIMITED_INFORMATION` returns either null
        // or a valid process handle owned and closed by `HandleGuard`.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let _guard = HandleGuard(handle);

        // SAFETY: `ProcessMemoryCountersEx2` is a `#[repr(C)]` POD struct of integer fields.
        let mut counters_ex2: ProcessMemoryCountersEx2 = unsafe { std::mem::zeroed() };
        counters_ex2.cb = size_of::<ProcessMemoryCountersEx2>() as u32;
        // SAFETY: `handle` is valid and `counters_ex2` is properly sized with `cb = size_of::<ProcessMemoryCountersEx2>()`.
        let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut counters_ex2, counters_ex2.cb) };
        if ok != 0 && counters_ex2.private_working_set_size > 0 {
            return Some(counters_ex2.private_working_set_size as u64);
        }

        // SAFETY: `VmCountersEx2` is a `#[repr(C)]` POD struct of integer fields.
        let mut vm_ex2: VmCountersEx2 = unsafe { std::mem::zeroed() };
        let mut return_len: u32 = 0;
        // SAFETY: `handle` is valid and `vm_ex2` matches the `PROCESS_VM_COUNTERS` (`VM_COUNTERS_EX2`) layout.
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

#[cfg(any(windows, test))]
const PDH_DEFAULT_ENGINE_3D_UTF16: &[u16] = &[b'3' as u16, b'D' as u16];

/// Parses the `pid_<N>_` prefix directly from a raw UTF-16 PDH instance name slice
/// (e.g. `pid_12345_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D` or
/// `pid_12345_luid_0x00000000_0x00012345_phys_0`) with zero heap allocations.
#[cfg(any(windows, test))]
pub(crate) fn parse_pdh_pid_utf16(wide: &[u16]) -> Option<u32> {
    const PREFIX: [u16; 4] = [b'p' as u16, b'i' as u16, b'd' as u16, b'_' as u16];
    if wide.len() <= PREFIX.len() || wide[..4] != PREFIX {
        return None;
    }
    let mut pid: u32 = 0;
    let mut digits = 0usize;
    for &ch in &wide[4..] {
        if ch == b'_' as u16 {
            return (digits > 0).then_some(pid);
        }
        if !(b'0' as u16..=b'9' as u16).contains(&ch) {
            return None;
        }
        pid = pid
            .checked_mul(10)?
            .checked_add((ch - b'0' as u16) as u32)?;
        digits += 1;
    }
    (digits > 0).then_some(pid)
}

/// Extracts the GPU engine type suffix (e.g. `"3D"`, `"VideoDecode"`, `"Compute"`) directly
/// from a raw UTF-16 PDH GPU Engine instance name slice without heap allocation.
#[cfg(any(windows, test))]
pub(crate) fn parse_pdh_gpu_engine_type_utf16(wide: &[u16]) -> &[u16] {
    const NEEDLE: [u16; 8] = [
        b'e' as u16,
        b'n' as u16,
        b'g' as u16,
        b't' as u16,
        b'y' as u16,
        b'p' as u16,
        b'e' as u16,
        b'_' as u16,
    ];
    if wide.len() > NEEDLE.len() {
        for idx in (0..=wide.len() - NEEDLE.len()).rev() {
            if wide[idx..idx + NEEDLE.len()] == NEEDLE {
                let tail = &wide[idx + NEEDLE.len()..];
                if !tail.is_empty() {
                    return tail;
                }
            }
        }
    }
    PDH_DEFAULT_ENGINE_3D_UTF16
}

/// Aggregates PDH GPU Engine samples directly from raw UTF-16 instance slices for `tracked_pids`
/// without allocating UTF-8 `String`s, summing utilization per engine type and taking the peak
/// engine utilization (Windows Task Manager semantics).
#[cfg(any(windows, test))]
pub(crate) fn aggregate_pdh_gpu_samples_utf16<'a, I>(tracked_pids: &HashSet<u32>, samples: I) -> f32
where
    I: IntoIterator<Item = (&'a [u16], f64)>,
{
    if tracked_pids.is_empty() {
        return 0.0;
    }
    let mut per_engine: HashMap<&'a [u16], f64> = HashMap::new();
    for (wide_name, value) in samples {
        if !value.is_finite() || value <= 0.0 {
            continue;
        }
        let Some(pid) = parse_pdh_pid_utf16(wide_name) else {
            continue;
        };
        if !tracked_pids.contains(&pid) {
            continue;
        }
        let eng = parse_pdh_gpu_engine_type_utf16(wide_name);
        *per_engine.entry(eng).or_insert(0.0) += value;
    }
    let max_engine = per_engine.values().copied().fold(0.0_f64, f64::max);
    round_tenths((max_engine as f32).clamp(0.0, 100.0))
}

/// Aggregates PDH `\GPU Process Memory(*)\Dedicated Usage` byte samples directly from raw UTF-16
/// instance slices for `tracked_pids`, returning total dedicated VRAM in MiB rounded to tenths.
#[cfg(any(windows, test))]
pub(crate) fn aggregate_pdh_vram_samples_mb_utf16<'a, I>(
    tracked_pids: &HashSet<u32>,
    samples: I,
) -> f64
where
    I: IntoIterator<Item = (&'a [u16], f64)>,
{
    if tracked_pids.is_empty() {
        return 0.0;
    }
    let mut total_bytes = 0.0_f64;
    for (wide_name, value) in samples {
        if !value.is_finite() || value <= 0.0 {
            continue;
        }
        let Some(pid) = parse_pdh_pid_utf16(wide_name) else {
            continue;
        };
        if tracked_pids.contains(&pid) {
            total_bytes += value;
        }
    }
    if total_bytes <= 0.0 {
        return 0.0;
    }
    ((total_bytes / (1024.0 * 1024.0)) * 10.0).round() / 10.0
}

#[cfg(windows)]
mod win_gpu {
    use super::{aggregate_pdh_gpu_samples_utf16, aggregate_pdh_vram_samples_mb_utf16};
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::sync::OnceLock;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_REMOTE, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W,
        PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    };

    pub(super) struct PdhGpuMonitor {
        query: usize,
        engine_counter: usize,
        vram_counter: usize,
        initialized: bool,
        has_baseline: bool,
        scratch: Vec<PDH_FMT_COUNTERVALUE_ITEM_W>,
    }

    // SAFETY: `PdhGpuMonitor` owns its PDH query/counter handles and scratch buffer exclusively
    // and is only accessed via `&mut self`.
    unsafe impl Send for PdhGpuMonitor {}

    impl PdhGpuMonitor {
        pub(super) fn new() -> Self {
            Self {
                query: 0,
                engine_counter: 0,
                vram_counter: 0,
                initialized: false,
                has_baseline: false,
                scratch: Vec::new(),
            }
        }

        fn ensure_initialized(&mut self) -> bool {
            if self.initialized {
                return self.query != 0 && (self.engine_counter != 0 || self.vram_counter != 0);
            }
            self.initialized = true;

            let mut hquery = PDH_HQUERY::default();
            // SAFETY: `hquery` is a valid stack out-pointer for `PdhOpenQueryW`.
            let open_status = unsafe { PdhOpenQueryW(None, 0, &mut hquery) };
            if open_status != 0 || hquery.is_invalid() {
                return false;
            }

            let engine_path: Vec<u16> = "\\GPU Engine(*)\\Utilization Percentage\0"
                .encode_utf16()
                .collect();
            let mut h_engine = PDH_HCOUNTER::default();
            // SAFETY: `hquery` is open, `engine_path` is NUL-terminated UTF-16, and `h_engine` is valid.
            let engine_status = unsafe {
                PdhAddEnglishCounterW(hquery, PCWSTR(engine_path.as_ptr()), 0, &mut h_engine)
            };
            let engine_handle = if engine_status == 0 && !h_engine.is_invalid() {
                h_engine.0 as usize
            } else {
                0
            };

            let vram_path: Vec<u16> = "\\GPU Process Memory(*)\\Dedicated Usage\0"
                .encode_utf16()
                .collect();
            let mut h_vram = PDH_HCOUNTER::default();
            // SAFETY: `hquery` is open, `vram_path` is NUL-terminated UTF-16, and `h_vram` is valid.
            let vram_status = unsafe {
                PdhAddEnglishCounterW(hquery, PCWSTR(vram_path.as_ptr()), 0, &mut h_vram)
            };
            let vram_handle = if vram_status == 0 && !h_vram.is_invalid() {
                h_vram.0 as usize
            } else {
                0
            };

            if engine_handle == 0 && vram_handle == 0 {
                // SAFETY: `hquery` was opened above and is closed once when no counters succeed.
                unsafe {
                    let _ = PdhCloseQuery(hquery);
                }
                return false;
            }

            // Initial baseline collect for rate/percentage counter calculation.
            // SAFETY: `hquery` is a valid open PDH query handle.
            let first_status = unsafe { PdhCollectQueryData(hquery) };
            self.query = hquery.0 as usize;
            self.engine_counter = engine_handle;
            self.vram_counter = vram_handle;
            self.has_baseline = first_status == 0;
            true
        }

        fn read_counter_into_scratch(&mut self, hcounter: PDH_HCOUNTER) -> usize {
            let mut buf_size: u32 = 0;
            let mut item_count: u32 = 0;
            // SAFETY: Passing `None` queries the required buffer size in bytes.
            let size_status = unsafe {
                PdhGetFormattedCounterArrayW(
                    hcounter,
                    PDH_FMT_DOUBLE,
                    &mut buf_size,
                    &mut item_count,
                    None,
                )
            };
            if (size_status != PDH_MORE_DATA && size_status != 0) || buf_size == 0 {
                return 0;
            }

            let elem_count = (buf_size as usize)
                .div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())
                .max(1);
            if self.scratch.len() < elem_count {
                self.scratch
                    .resize(elem_count, PDH_FMT_COUNTERVALUE_ITEM_W::default());
            }
            let mut actual_buf_size =
                (self.scratch.len() * size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()) as u32;
            // SAFETY: `self.scratch` is properly aligned and sized for `actual_buf_size` bytes.
            let read_status = unsafe {
                PdhGetFormattedCounterArrayW(
                    hcounter,
                    PDH_FMT_DOUBLE,
                    &mut actual_buf_size,
                    &mut item_count,
                    Some(self.scratch.as_mut_ptr()),
                )
            };
            if read_status != 0 || item_count == 0 {
                return 0;
            }
            (item_count as usize).min(self.scratch.len())
        }

        /// Samples `(gpu_usage_pct, dedicated_vram_mb)` for `tracked_pids` in a single PDH
        /// query collection, filtering PIDs directly on raw UTF-16 slices with zero String allocations.
        pub(super) fn sample_for_pids(&mut self, tracked_pids: &HashSet<u32>) -> (f32, f64) {
            if tracked_pids.is_empty() || !self.ensure_initialized() {
                return (0.0, 0.0);
            }
            let hquery = PDH_HQUERY(self.query as *mut c_void);
            // SAFETY: `hquery` is a valid open PDH query handle.
            if unsafe { PdhCollectQueryData(hquery) } != 0 {
                return (0.0, 0.0);
            }

            let had_baseline = self.has_baseline;
            self.has_baseline = true;

            let mut gpu_usage_pct = 0.0_f32;
            if had_baseline && self.engine_counter != 0 {
                let count = self
                    .read_counter_into_scratch(PDH_HCOUNTER(self.engine_counter as *mut c_void));
                if count > 0 {
                    gpu_usage_pct = aggregate_pdh_gpu_samples_utf16(
                        tracked_pids,
                        self.scratch[..count].iter().filter_map(|item| {
                            if (item.FmtValue.CStatus != PDH_CSTATUS_VALID_DATA
                                && item.FmtValue.CStatus != PDH_CSTATUS_NEW_DATA)
                                || item.szName.is_null()
                            {
                                return None;
                            }
                            // SAFETY: `PDH_FMT_DOUBLE` populates `doubleValue` in the union.
                            let val = unsafe { item.FmtValue.Anonymous.doubleValue };
                            if !val.is_finite() || val <= 0.0 {
                                return None;
                            }
                            // SAFETY: `szName` is a NUL-terminated UTF-16 string stored inside `self.scratch`.
                            let wide = unsafe { wide_ptr_to_slice(item.szName.0, 1024) };
                            Some((wide, val))
                        }),
                    );
                }
            }

            let mut vram_mb = 0.0_f64;
            if self.vram_counter != 0 {
                let count =
                    self.read_counter_into_scratch(PDH_HCOUNTER(self.vram_counter as *mut c_void));
                if count > 0 {
                    vram_mb = aggregate_pdh_vram_samples_mb_utf16(
                        tracked_pids,
                        self.scratch[..count].iter().filter_map(|item| {
                            if (item.FmtValue.CStatus != PDH_CSTATUS_VALID_DATA
                                && item.FmtValue.CStatus != PDH_CSTATUS_NEW_DATA)
                                || item.szName.is_null()
                            {
                                return None;
                            }
                            // SAFETY: `PDH_FMT_DOUBLE` populates `doubleValue` in the union.
                            let val = unsafe { item.FmtValue.Anonymous.doubleValue };
                            if !val.is_finite() || val <= 0.0 {
                                return None;
                            }
                            // SAFETY: `szName` is a NUL-terminated UTF-16 string stored inside `self.scratch`.
                            let wide = unsafe { wide_ptr_to_slice(item.szName.0, 1024) };
                            Some((wide, val))
                        }),
                    );
                }
            }

            (gpu_usage_pct, vram_mb)
        }
    }

    impl Drop for PdhGpuMonitor {
        fn drop(&mut self) {
            if self.query != 0 {
                // SAFETY: `self.query` is an open `PDH_HQUERY` owned solely by this struct.
                unsafe {
                    let _ = PdhCloseQuery(PDH_HQUERY(self.query as *mut c_void));
                }
                self.query = 0;
                self.engine_counter = 0;
                self.vram_counter = 0;
            }
        }
    }

    /// Borrows a NUL-terminated UTF-16 pointer as `&[u16]` (capped at `max_len`) with zero allocations.
    ///
    /// # Safety
    /// `ptr` must be null or point to a valid NUL-terminated UTF-16 buffer readable for up to
    /// `max_len` code units for lifetime `'a`.
    unsafe fn wide_ptr_to_slice<'a>(ptr: *const u16, max_len: usize) -> &'a [u16] {
        if ptr.is_null() {
            return &[];
        }
        let mut len = 0usize;
        while len < max_len {
            // SAFETY: Caller guarantees `ptr` points to a readable NUL-terminated UTF-16 buffer.
            if unsafe { *ptr.add(len) } == 0 {
                break;
            }
            len += 1;
        }
        // SAFETY: `ptr` is valid and non-null for `len` contiguous `u16` elements for `'a`.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }

    /// Resolves and caches the primary DXGI adapter name ONCE per process (zero per-tick
    /// `CreateDXGIFactory1` or `EnumAdapters1` churn).
    pub(super) fn cached_dxgi_adapter_name() -> Option<String> {
        static ADAPTER_NAME: OnceLock<Option<String>> = OnceLock::new();
        ADAPTER_NAME
            .get_or_init(|| {
                // SAFETY: `CreateDXGIFactory1` initializes a COM-free DXGI factory interface.
                let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
                    return None;
                };

                let mut hw_best_vram: usize = 0;
                let mut hw_adapter_name: Option<String> = None;
                let mut sw_adapter_name: Option<String> = None;

                let mut idx = 0u32;
                loop {
                    // SAFETY: `EnumAdapters1` returns `Err` once `idx` reaches the adapter count.
                    let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
                        break;
                    };
                    idx = idx.saturating_add(1);

                    // SAFETY: `GetDesc1` populates `DXGI_ADAPTER_DESC1` for the valid adapter.
                    let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
                        continue;
                    };

                    let end = desc
                        .Description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.Description.len());
                    let name = String::from_utf16_lossy(&desc.Description[..end])
                        .trim()
                        .to_string();
                    if name.is_empty() {
                        continue;
                    }

                    let is_software = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0
                        || (desc.Flags & DXGI_ADAPTER_FLAG_REMOTE.0 as u32) != 0;
                    if !is_software {
                        if hw_adapter_name.is_none() || desc.DedicatedVideoMemory > hw_best_vram {
                            hw_best_vram = desc.DedicatedVideoMemory;
                            hw_adapter_name = Some(name);
                        }
                    } else if sw_adapter_name.is_none() {
                        sw_adapter_name = Some(name);
                    }
                }

                hw_adapter_name.or(sw_adapter_name)
            })
            .clone()
    }
}

#[cfg(not(windows))]
mod win_gpu {
    use std::collections::HashSet;

    pub(super) struct PdhGpuMonitor;

    impl PdhGpuMonitor {
        pub(super) fn new() -> Self {
            Self
        }

        pub(super) fn sample_for_pids(&mut self, _tracked_pids: &HashSet<u32>) -> (f32, f64) {
            (0.0, 0.0)
        }
    }

    pub(super) fn cached_dxgi_adapter_name() -> Option<String> {
        None
    }
}

use win_gpu::{cached_dxgi_adapter_name, PdhGpuMonitor};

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
}
