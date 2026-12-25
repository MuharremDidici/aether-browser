use crate::backdrop::{is_windows_11_build_or_newer, query_windows_version};
use aether_platform::{
    GpuTelemetry, OsInfo, OsKind, PlatformError, PlatformTelemetry, SystemMemoryStats,
};

/// Real Windows [`PlatformTelemetry`] reporting Windows version, OS locale,
/// `PrivateWorkingSetSize`, system RAM via `GlobalMemoryStatusEx`, and DXGI GPU telemetry.
#[derive(Debug, Default, Clone)]
pub struct WinTelemetry;

impl WinTelemetry {
    /// Creates a new [`WinTelemetry`] collector.
    pub fn new() -> Self {
        Self
    }

    /// Queries the host Windows user default BCP-47 locale name (e.g. `"en-US"`, `"tr-TR"`).
    pub fn os_locale(&self) -> String {
        win_tel::query_os_locale()
    }

    /// Queries `PrivateWorkingSetSize` in bytes for `pid`.
    pub fn query_private_working_set_bytes(&self, pid: u32) -> Result<u64, PlatformError> {
        if pid == 0 {
            return Err(PlatformError::InvalidInput("pid cannot be 0".to_string()));
        }
        win_tel::query_process_memory(pid).map(|(_, priv_ws)| priv_ws)
    }
}

impl PlatformTelemetry for WinTelemetry {
    fn os_info(&self) -> OsInfo {
        let (major, minor, build) = query_windows_version();
        let os_version = if major == 0 {
            "unknown".to_string()
        } else if is_windows_11_build_or_newer(major, build) {
            format!("11 ({major}.{minor}.{build})")
        } else {
            format!("{major}.{minor}.{build}")
        };
        OsInfo {
            os_kind: OsKind::Windows,
            os_version,
            arch: std::env::consts::ARCH.to_string(),
            is_wayland: false,
        }
    }

    fn gpu_telemetry(&self) -> Result<GpuTelemetry, PlatformError> {
        win_tel::query_dxgi_gpu()
    }

    fn memory_stats(&self) -> Result<SystemMemoryStats, PlatformError> {
        let (total_ram_mb, available_ram_mb) = win_tel::query_system_memory_mb()?;
        let (ws_bytes, priv_bytes) = win_tel::query_process_memory(std::process::id())?;
        Ok(SystemMemoryStats {
            total_ram_mb,
            available_ram_mb,
            process_rss_mb: ws_bytes / (1024 * 1024),
            process_private_mb: priv_bytes / (1024 * 1024),
        })
    }
}

#[cfg(windows)]
mod win_tel {
    use aether_platform::{GpuTelemetry, PlatformError};
    use core::ffi::c_void;
    use std::mem::size_of;
    use std::sync::{Mutex, OnceLock};
    use windows::core::Interface;
    use windows::Win32::Globalization::{GetUserDefaultLocaleName, GetUserDefaultUILanguage};
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_ADAPTER_FLAG_REMOTE,
        DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
    };

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[repr(C)]
    struct ProcessMemoryCountersEx {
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
    }

    struct CachedDxgiFactory(IDXGIFactory1);
    // SAFETY: Access is serialized through a `Mutex` and DXGI factories are thread-safe COM objects.
    unsafe impl Send for CachedDxgiFactory {}

    fn cached_dxgi_factory() -> Option<&'static Mutex<CachedDxgiFactory>> {
        static FACTORY: OnceLock<Option<Mutex<CachedDxgiFactory>>> = OnceLock::new();
        FACTORY
            .get_or_init(|| {
                // SAFETY: Calls standard DXGI factory constructor returning an owned COM interface on success.
                unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }
                    .ok()
                    .map(|f| Mutex::new(CachedDxgiFactory(f)))
            })
            .as_ref()
    }

    #[repr(C)]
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
    #[allow(non_snake_case)]
    struct MemoryStatusEx {
        dwLength: u32,
        dwMemoryLoad: u32,
        ullTotalPhys: u64,
        ullAvailPhys: u64,
        ullTotalPageFile: u64,
        ullAvailPageFile: u64,
        ullTotalVirtual: u64,
        ullAvailVirtual: u64,
        ullAvailExtendedVirtual: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
        fn CloseHandle(object: *mut c_void) -> i32;
        fn GetLastError() -> u32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut c_void, cb: u32) -> i32;
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }

    struct HandleGuard(*mut c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned non-null Win32 handle closed exactly once on drop.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    pub fn query_os_locale() -> String {
        let mut buf = [0u16; 85];
        // SAFETY: `buf` is sized to `LOCALE_NAME_MAX_LENGTH` (85).
        let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
        if len > 1 {
            let trimmed_len = (len as usize).saturating_sub(1).min(buf.len());
            let locale = String::from_utf16_lossy(&buf[..trimmed_len]);
            if !locale.trim().is_empty() {
                return locale;
            }
        }
        // Fallback to full 15-locale table matching `aether-core::models::settings::locale`.
        // SAFETY: `GetUserDefaultUILanguage` takes no pointers and always returns a `LANGID`.
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        let primary = lang_id & 0x03FF;
        let sub = (lang_id >> 10) & 0x3F;
        match primary {
            0x1F => "tr-TR",
            0x07 => "de-DE",
            0x0C => "fr-FR",
            0x0A => "es-ES",
            0x01 => "ar-SA",
            0x0D => "he-IL",
            0x29 => "fa-IR",
            0x11 => "ja-JP",
            0x04 => match sub {
                0x01 | 0x03 | 0x05 => "zh-TW",
                _ => "zh-CN",
            },
            0x12 => "ko-KR",
            0x19 => "ru-RU",
            0x22 => "uk-UA",
            0x15 => "pl-PL",
            _ => "en-US",
        }
        .to_string()
    }

    pub fn query_system_memory_mb() -> Result<(u64, u64), PlatformError> {
        // SAFETY: `MemoryStatusEx` is a plain-old-data `#[repr(C)]` struct where zero is valid.
        let mut status: MemoryStatusEx = unsafe { std::mem::zeroed() };
        status.dwLength = size_of::<MemoryStatusEx>() as u32;
        // SAFETY: `status` is stack-allocated with `dwLength` initialized to its exact struct size.
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `GlobalMemoryStatusEx` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Internal(format!(
                "GlobalMemoryStatusEx failed with error {err}"
            )));
        }
        Ok((
            status.ullTotalPhys / (1024 * 1024),
            status.ullAvailPhys / (1024 * 1024),
        ))
    }

    pub fn query_process_memory(pid: u32) -> Result<(u64, u64), PlatformError> {
        // SAFETY: Requests `PROCESS_QUERY_LIMITED_INFORMATION` for `pid`; non-null handle is closed by `HandleGuard`.
        let proc_h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if proc_h.is_null() {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `OpenProcess` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::PermissionDenied(format!(
                "OpenProcess({pid}) failed with error {err}"
            )));
        }
        let _guard = HandleGuard(proc_h);

        // SAFETY: `ProcessMemoryCountersEx2` is a plain-old-data `#[repr(C)]` struct where zero is valid.
        let mut counters_v2: ProcessMemoryCountersEx2 = unsafe { std::mem::zeroed() };
        counters_v2.cb = size_of::<ProcessMemoryCountersEx2>() as u32;
        // SAFETY: `proc_h` is valid with query rights and `counters_v2.cb` matches the exact struct size.
        if unsafe {
            K32GetProcessMemoryInfo(
                proc_h,
                std::ptr::from_mut(&mut counters_v2).cast::<c_void>(),
                counters_v2.cb,
            )
        } != 0
        {
            return Ok((
                counters_v2.working_set_size as u64,
                counters_v2.private_working_set_size as u64,
            ));
        }

        // Fallback for Windows builds lacking `PROCESS_MEMORY_COUNTERS_EX2` (pre-Win11 22H2 / Win10).
        // SAFETY: `ProcessMemoryCountersEx` is a plain-old-data `#[repr(C)]` struct where zero is valid.
        let mut counters_ex: ProcessMemoryCountersEx = unsafe { std::mem::zeroed() };
        counters_ex.cb = size_of::<ProcessMemoryCountersEx>() as u32;
        // SAFETY: `proc_h` is valid with query rights and `counters_ex.cb` matches the exact struct size.
        if unsafe {
            K32GetProcessMemoryInfo(
                proc_h,
                std::ptr::from_mut(&mut counters_ex).cast::<c_void>(),
                counters_ex.cb,
            )
        } == 0
        {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `K32GetProcessMemoryInfo` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Internal(format!(
                "K32GetProcessMemoryInfo failed with error {err}"
            )));
        }
        Ok((
            counters_ex.working_set_size as u64,
            counters_ex.private_usage as u64,
        ))
    }

    pub fn query_dxgi_gpu() -> Result<GpuTelemetry, PlatformError> {
        let Some(factory_mutex) = cached_dxgi_factory() else {
            return Ok(GpuTelemetry {
                adapter_name: "Software Rasterizer".to_string(),
                vendor_id: 0,
                vram_used_mb: 0,
                vram_total_mb: 0,
                hardware_accelerated: false,
                zero_copy_scanout_active: false,
                driver_version: None,
            });
        };
        let guard = factory_mutex
            .lock()
            .map_err(|e| PlatformError::Internal(format!("DXGI factory mutex poisoned: {e}")))?;
        let factory = &guard.0;

        let mut best_hw: Option<GpuTelemetry> = None;
        let mut best_sw: Option<GpuTelemetry> = None;
        let mut idx = 0u32;
        // SAFETY: `factory` is a valid `IDXGIFactory1` interface; `EnumAdapters1` terminates when returning `Err`.
        while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
            idx = idx.saturating_add(1);
            // SAFETY: `adapter` is a valid `IDXGIAdapter1` returned by `EnumAdapters1`.
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
                continue;
            };
            let is_sw = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0
                || (desc.Flags & DXGI_ADAPTER_FLAG_REMOTE.0 as u32) != 0;
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end])
                .trim()
                .to_string();

            let mut vram_used_mb = 0u64;
            if let Ok(adapter3) = adapter.cast::<IDXGIAdapter3>() {
                let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                // SAFETY: `adapter3` is a valid `IDXGIAdapter3` and `info` is an initialized stack out-parameter.
                if unsafe {
                    adapter3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
                }
                .is_ok()
                {
                    vram_used_mb = info.CurrentUsage / (1024 * 1024);
                }
            }
            let vram_total_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
            let candidate = GpuTelemetry {
                adapter_name: if name.is_empty() {
                    "DXGI Adapter".to_string()
                } else {
                    name
                },
                vendor_id: desc.VendorId,
                vram_used_mb,
                vram_total_mb,
                hardware_accelerated: !is_sw,
                // DXGI adapter enumeration alone does not prove active zero-copy swapchain scanout.
                zero_copy_scanout_active: false,
                driver_version: None,
            };
            if !is_sw {
                let replace = best_hw
                    .as_ref()
                    .is_none_or(|prev| candidate.vram_total_mb > prev.vram_total_mb);
                if replace {
                    best_hw = Some(candidate);
                }
            } else if best_sw.is_none() {
                best_sw = Some(candidate);
            }
        }

        Ok(best_hw.or(best_sw).unwrap_or(GpuTelemetry {
            adapter_name: "Software Rasterizer".to_string(),
            vendor_id: 0,
            vram_used_mb: 0,
            vram_total_mb: 0,
            hardware_accelerated: false,
            zero_copy_scanout_active: false,
            driver_version: None,
        }))
    }
}

#[cfg(not(windows))]
mod win_tel {
    use aether_platform::{GpuTelemetry, PlatformError};

    pub fn query_os_locale() -> String {
        "en-US".to_string()
    }

    pub fn query_system_memory_mb() -> Result<(u64, u64), PlatformError> {
        Err(PlatformError::Unsupported(
            "Win32 telemetry is only available on Windows".to_string(),
        ))
    }

    pub fn query_process_memory(_pid: u32) -> Result<(u64, u64), PlatformError> {
        Err(PlatformError::Unsupported(
            "Win32 telemetry is only available on Windows".to_string(),
        ))
    }

    pub fn query_dxgi_gpu() -> Result<GpuTelemetry, PlatformError> {
        Err(PlatformError::Unsupported(
            "DXGI telemetry is only available on Windows".to_string(),
        ))
    }
}
