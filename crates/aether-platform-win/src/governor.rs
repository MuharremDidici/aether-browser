use aether_platform::{MemoryPressure, PlatformError, PlatformResourceGovernor, ProcessQosTier};
use std::collections::HashMap;
use std::sync::Mutex;

/// Classifies Windows memory pressure from `(total_ram_mb, available_ram_mb, memory_load_pct)`.
pub fn classify_win_memory_pressure(
    total_ram_mb: u64,
    available_ram_mb: u64,
    memory_load_pct: u32,
) -> MemoryPressure {
    if memory_load_pct >= 92 || (total_ram_mb > 0 && available_ram_mb <= 512) {
        MemoryPressure::Critical
    } else if memory_load_pct >= 80 || (total_ram_mb > 0 && available_ram_mb <= 1536) {
        MemoryPressure::Moderate
    } else {
        MemoryPressure::Normal
    }
}

/// Real Windows [`PlatformResourceGovernor`] using `SetProcessInformation(ProcessPowerThrottling)`
/// EcoQoS, `SetProcessWorkingSetSizeEx`, Job Objects, and `GlobalMemoryStatusEx`.
#[derive(Debug, Default)]
pub struct WinResourceGovernor {
    #[cfg(windows)]
    jobs: Mutex<HashMap<u32, win_gov::SendJobHandle>>,
    #[cfg(not(windows))]
    jobs: Mutex<HashMap<u32, ()>>,
}

impl WinResourceGovernor {
    /// Creates a new [`WinResourceGovernor`].
    pub fn new() -> Self {
        Self::default()
    }
}

impl PlatformResourceGovernor for WinResourceGovernor {
    fn set_process_qos(&self, pid: u32, tier: ProcessQosTier) -> Result<(), PlatformError> {
        if pid == 0 {
            return Err(PlatformError::InvalidInput("pid cannot be 0".to_string()));
        }
        win_gov::set_process_qos(pid, tier)
    }

    fn trim_working_set(&self, pid: u32) -> Result<(), PlatformError> {
        if pid == 0 {
            return Err(PlatformError::InvalidInput("pid cannot be 0".to_string()));
        }
        win_gov::trim_working_set(pid)
    }

    fn apply_memory_limit_mb(&self, pid: u32, limit_mb: u64) -> Result<(), PlatformError> {
        if pid == 0 || limit_mb == 0 {
            return Err(PlatformError::InvalidInput(
                "pid and limit_mb must be positive".to_string(),
            ));
        }
        #[cfg(windows)]
        {
            let mut guard = self
                .jobs
                .lock()
                .map_err(|e| PlatformError::Internal(e.to_string()))?;
            guard.retain(|&existing_pid, _| win_gov::is_pid_alive(existing_pid));
            if let Some(existing_job) = guard.get(&pid) {
                // Reuse the existing Job Object instead of stacking unnamed Job Objects on repeated calls.
                return win_gov::update_job_memory_limit(existing_job, limit_mb);
            }
            let job = win_gov::apply_job_memory_limit(pid, limit_mb)?;
            guard.insert(pid, job);
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = &self.jobs;
            Err(PlatformError::Unsupported(
                "Win32 Job Objects are only available on Windows".to_string(),
            ))
        }
    }

    fn memory_pressure(&self) -> Result<MemoryPressure, PlatformError> {
        win_gov::memory_pressure()
    }
}

#[cfg(windows)]
pub use win_gov::{
    set_process_eco_qos, trim_process_working_set_with_delta, ProcessPowerThrottlingState,
    BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_INFORMATION_CLASS_POWER_THROTTLING,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_SET_INFORMATION,
};

#[cfg(windows)]
mod win_gov {
    use super::classify_win_memory_pressure;
    use aether_platform::{MemoryPressure, PlatformError, ProcessQosTier};
    use core::ffi::c_void;
    use std::ptr::{null, null_mut};

    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_SET_QUOTA: u32 = 0x0100;
    pub const PROCESS_SET_INFORMATION: u32 = 0x0200;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    pub const PROCESS_INFORMATION_CLASS_POWER_THROTTLING: u32 = 4;
    pub const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
    pub const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x0000_0001;

    const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;
    pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    pub const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
    const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_PROCESS_MEMORY: u32 = 0x0000_0100;

    #[repr(C)]
    pub struct ProcessPowerThrottlingState {
        pub version: u32,
        pub control_mask: u32,
        pub state_mask: u32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCounters {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
    }

    #[repr(C)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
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
        fn GetExitCodeProcess(process: *mut c_void, exit_code: *mut u32) -> i32;
        fn GetLastError() -> u32;
        fn SetProcessInformation(
            process: *mut c_void,
            process_information_class: u32,
            process_information: *const c_void,
            process_information_size: u32,
        ) -> i32;
        fn SetPriorityClass(process: *mut c_void, priority_class: u32) -> i32;
        fn SetProcessWorkingSetSizeEx(
            process: *mut c_void,
            min_working_set: usize,
            max_working_set: usize,
            flags: u32,
        ) -> i32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut c_void, cb: u32) -> i32;
        fn CreateJobObjectW(job_attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: u32,
            info: *const c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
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

    #[derive(Debug)]
    pub struct SendJobHandle(*mut c_void);

    // SAFETY: Win32 Job Object handle is exclusively owned and protected by `Mutex`.
    unsafe impl Send for SendJobHandle {}

    impl Drop for SendJobHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned non-null Win32 Job Object handle closed once on drop.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
                self.0 = null_mut();
            }
        }
    }

    pub fn is_pid_alive(pid: u32) -> bool {
        const STILL_ACTIVE: u32 = 259;
        // SAFETY: Requests query-only rights for `pid`; non-null handle is closed by `HandleGuard`.
        let proc_h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if proc_h.is_null() {
            return false;
        }
        let _guard = HandleGuard(proc_h);
        let mut exit_code: u32 = 0;
        // SAFETY: `proc_h` is valid and `exit_code` is a writable stack `u32`.
        unsafe { GetExitCodeProcess(proc_h, &mut exit_code) != 0 && exit_code == STILL_ACTIVE }
    }

    /// Reads `WorkingSetSize` in bytes for an open process handle with `PROCESS_QUERY_LIMITED_INFORMATION`.
    ///
    /// # Safety
    /// `proc_h` must be a valid open process handle with `PROCESS_QUERY_LIMITED_INFORMATION`.
    unsafe fn read_working_set_bytes(proc_h: *mut c_void) -> Option<usize> {
        let mut pmc: ProcessMemoryCounters = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        if K32GetProcessMemoryInfo(
            proc_h,
            std::ptr::from_mut(&mut pmc).cast::<c_void>(),
            pmc.cb,
        ) != 0
        {
            Some(pmc.WorkingSetSize)
        } else {
            None
        }
    }

    /// Enables or disables Windows EcoQoS (`ProcessPowerThrottling` ExecutionSpeed)
    /// and `BELOW_NORMAL_PRIORITY_CLASS` (vs `NORMAL_PRIORITY_CLASS`) on a process PID.
    pub fn set_process_eco_qos(pid: u32, enable_eco: bool) -> bool {
        if pid == 0 {
            return false;
        }
        let tier = if enable_eco {
            ProcessQosTier::Eco
        } else {
            ProcessQosTier::Normal
        };
        set_process_qos(pid, tier).is_ok()
    }

    /// Trims unused working-set RAM pages for `pid` and returns `Some(freed_bytes)` on success.
    pub fn trim_process_working_set_with_delta(pid: u32) -> Option<u64> {
        if pid == 0 {
            return None;
        }
        // SAFETY: Requests bounded quota + query rights for `pid`; non-null handles are owned by `HandleGuard`.
        let proc_h = unsafe {
            OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if proc_h.is_null() {
            return None;
        }
        let _guard = HandleGuard(proc_h);
        // SAFETY: `proc_h` is a live process handle opened with `PROCESS_QUERY_LIMITED_INFORMATION`.
        let before = unsafe { read_working_set_bytes(proc_h) };
        // SAFETY: `proc_h` is a live process handle opened with `PROCESS_SET_QUOTA`; `usize::MAX` requests trim.
        if unsafe { SetProcessWorkingSetSizeEx(proc_h, usize::MAX, usize::MAX, 0) } == 0 {
            return None;
        }
        // SAFETY: `proc_h` remains open and valid for reading the post-trim working set.
        let after = unsafe { read_working_set_bytes(proc_h) };
        let freed = match (before, after) {
            (Some(b), Some(a)) => b.saturating_sub(a) as u64,
            _ => 0,
        };
        Some(freed)
    }

    pub fn set_process_qos(pid: u32, tier: ProcessQosTier) -> Result<(), PlatformError> {
        // SAFETY: Requests `PROCESS_SET_INFORMATION` for `pid`; non-null handle is closed by `HandleGuard`.
        let proc_h = unsafe { OpenProcess(PROCESS_SET_INFORMATION, 0, pid) };
        if proc_h.is_null() {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `OpenProcess` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::PermissionDenied(format!(
                "OpenProcess({pid}) failed with Win32 error {err}"
            )));
        }
        let _guard = HandleGuard(proc_h);

        let enable_eco = matches!(tier, ProcessQosTier::Eco | ProcessQosTier::Suspended);
        let state = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            state_mask: if enable_eco {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };
        // SAFETY: `proc_h` is valid and `state` is a live `#[repr(C)]` struct matching the passed byte size.
        let qos_ok = unsafe {
            SetProcessInformation(
                proc_h,
                PROCESS_INFORMATION_CLASS_POWER_THROTTLING,
                (&state as *const ProcessPowerThrottlingState).cast::<c_void>(),
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            ) != 0
        };
        let qos_err = if !qos_ok {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `SetProcessInformation` failed.
            Some(unsafe { GetLastError() })
        } else {
            None
        };

        let prio_class = match tier {
            ProcessQosTier::Interactive => ABOVE_NORMAL_PRIORITY_CLASS,
            ProcessQosTier::Normal => NORMAL_PRIORITY_CLASS,
            ProcessQosTier::Eco => BELOW_NORMAL_PRIORITY_CLASS,
            ProcessQosTier::Suspended => IDLE_PRIORITY_CLASS,
        };
        // SAFETY: `proc_h` is valid and `prio_class` is a documented Win32 priority class constant.
        if unsafe { SetPriorityClass(proc_h, prio_class) } == 0 {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `SetPriorityClass` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Internal(match qos_err {
                Some(qe) => format!(
                    "SetProcessInformation failed ({qe}) and SetPriorityClass failed ({err})"
                ),
                None => format!("SetPriorityClass failed with error {err}"),
            }));
        }
        if let Some(qe) = qos_err {
            return Err(PlatformError::Internal(format!(
                "SetProcessInformation(ProcessPowerThrottling) failed with error {qe} (priority class updated)"
            )));
        }
        Ok(())
    }

    pub fn trim_working_set(pid: u32) -> Result<(), PlatformError> {
        // SAFETY: Requests quota + query rights for `pid`; non-null handle is closed by `HandleGuard`.
        let proc_h = unsafe {
            OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if proc_h.is_null() {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `OpenProcess` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::PermissionDenied(format!(
                "OpenProcess({pid}) failed with Win32 error {err}"
            )));
        }
        let _guard = HandleGuard(proc_h);

        // SAFETY: `proc_h` is valid with `PROCESS_SET_QUOTA`; `usize::MAX` triggers working-set trim.
        let ok = unsafe { SetProcessWorkingSetSizeEx(proc_h, usize::MAX, usize::MAX, 0) != 0 };
        if !ok {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `SetProcessWorkingSetSizeEx` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Internal(format!(
                "SetProcessWorkingSetSizeEx failed with error {err}"
            )));
        }
        Ok(())
    }

    pub fn update_job_memory_limit(
        job: &SendJobHandle,
        limit_mb: u64,
    ) -> Result<(), PlatformError> {
        let limit_bytes_u64 = limit_mb.saturating_mul(1024 * 1024);
        let limit_bytes = usize::try_from(limit_bytes_u64).map_err(|_| {
            PlatformError::InvalidInput("memory limit exceeds platform pointer size".to_string())
        })?;

        // SAFETY: `JobObjectExtendedLimitInformation` is a plain-old-data `#[repr(C)]` struct where zero is valid.
        let mut info: JobObjectExtendedLimitInformation = unsafe { std::mem::zeroed() };
        info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        info.process_memory_limit = limit_bytes;

        // SAFETY: `job.0` is a valid Job Object handle and `info` matches the supplied byte length.
        let ok = unsafe {
            SetInformationJobObject(
                job.0,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&info as *const JobObjectExtendedLimitInformation).cast::<c_void>(),
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
            ) != 0
        };
        if !ok {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `SetInformationJobObject` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Internal(format!(
                "SetInformationJobObject failed with error {err}"
            )));
        }
        Ok(())
    }

    pub fn apply_job_memory_limit(pid: u32, limit_mb: u64) -> Result<SendJobHandle, PlatformError> {
        // SAFETY: Creates an unnamed Win32 Job Object owned exclusively by `SendJobHandle`.
        let job_h = unsafe { CreateJobObjectW(null(), null()) };
        if job_h.is_null() {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `CreateJobObjectW` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Internal(format!(
                "CreateJobObjectW failed with error {err}"
            )));
        }
        let job_guard = SendJobHandle(job_h);
        update_job_memory_limit(&job_guard, limit_mb)?;

        // SAFETY: Requests quota + terminate rights for `pid`; non-null handle is closed by `HandleGuard`.
        let proc_h = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        if proc_h.is_null() {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `OpenProcess` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::PermissionDenied(format!(
                "OpenProcess({pid}) failed with error {err}"
            )));
        }
        let _proc_guard = HandleGuard(proc_h);

        // SAFETY: Both `job_guard.0` and `proc_h` are valid live kernel handles.
        if unsafe { AssignProcessToJobObject(job_guard.0, proc_h) } == 0 {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `AssignProcessToJobObject` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Internal(format!(
                "AssignProcessToJobObject failed with error {err}"
            )));
        }
        Ok(job_guard)
    }

    pub fn memory_pressure() -> Result<MemoryPressure, PlatformError> {
        // SAFETY: `MemoryStatusEx` is a plain-old-data `#[repr(C)]` struct where zero is valid.
        let mut status: MemoryStatusEx = unsafe { std::mem::zeroed() };
        status.dwLength = std::mem::size_of::<MemoryStatusEx>() as u32;
        // SAFETY: `status` is stack-allocated with `dwLength` initialized to its exact struct size.
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `GlobalMemoryStatusEx` failed.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Internal(format!(
                "GlobalMemoryStatusEx failed with error {err}"
            )));
        }
        let total_mb = status.ullTotalPhys / (1024 * 1024);
        let avail_mb = status.ullAvailPhys / (1024 * 1024);
        Ok(classify_win_memory_pressure(
            total_mb,
            avail_mb,
            status.dwMemoryLoad,
        ))
    }
}

#[cfg(not(windows))]
mod win_gov {
    use aether_platform::{MemoryPressure, PlatformError, ProcessQosTier};

    pub fn set_process_qos(_pid: u32, _tier: ProcessQosTier) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(
            "Win32 ProcessPowerThrottling is only available on Windows".to_string(),
        ))
    }

    pub fn trim_working_set(_pid: u32) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(
            "Win32 SetProcessWorkingSetSizeEx is only available on Windows".to_string(),
        ))
    }

    pub fn memory_pressure() -> Result<MemoryPressure, PlatformError> {
        Err(PlatformError::Unsupported(
            "Win32 GlobalMemoryStatusEx is only available on Windows".to_string(),
        ))
    }
}
