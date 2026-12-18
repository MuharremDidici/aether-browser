//! Native Windows resource controls, safety utilities, and orphan cleanup:
//! - Opera GX+ CPU Limiter via Win32 Job Objects (`JobObjectCpuRateControlInformation`)
//! - Immediate RAM trimming via `SetProcessWorkingSetSizeEx(..., -1, -1, 0)`
//! - Safe file opening (`ShellExecuteW`) and Explorer reveal (`SHOpenFolderAndSelectItems`)
//! - Mark-of-the-Web (`Zone.Identifier` ADS) and hardened filename sanitization
//! - Orphan `%TEMP%\AetherBrowserPrivate-*` profile directory sweeper

use std::path::Path;

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "CONIN$", "CONOUT$", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5",
    "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9",
];

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' // LRE, RLE, PDF, LRO, RLO
            | '\u{2066}'..='\u{2069}' // LRI, RLI, FSI, PDI
            | '\u{200E}'
            | '\u{200F}'
            | '\u{061C}'
    )
}

/// Hardens untrusted download/image filenames against RLO spoofing (`U+202E`),
/// path traversal (`..`), control characters, shell metacharacters, and Windows reserved names.
pub fn sanitize_filename(name: &str) -> String {
    // Take only the final path component to defeat traversal
    let base = name
        .rsplit(['/', '\\'])
        .find(|seg| !seg.trim().is_empty())
        .unwrap_or("download.bin");

    let mut cleaned: String = base
        .chars()
        .filter(|&c| !is_bidi_control(c))
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '&' | '^' | '%' | '!' | ';'
            | '`' | '$' => '_',
            c if (c as u32) < 0x20 || c as u32 == 0x7F => '_',
            other => other,
        })
        .collect();

    // Prevent path traversal tokens and trailing dots/spaces (invalid on Windows NTFS)
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "_");
    }
    let trimmed = cleaned.trim_matches(|c: char| c == ' ' || c == '.');
    let mut result = if trimmed.is_empty() || trimmed.chars().all(|c| c == '_') {
        "download.bin".to_string()
    } else {
        trimmed.to_string()
    };

    // Guard against Windows reserved device names, including multi-dot stems like `CON.tar.gz`
    let first_seg = result.split('.').next().unwrap_or("").trim_end_matches(' ');
    if WINDOWS_RESERVED_NAMES
        .iter()
        .any(|r| r.eq_ignore_ascii_case(first_seg))
    {
        result = format!("_{result}");
    }

    // Enforce sensible max filename length (preserving extension)
    if result.len() > 200 {
        let ext = Path::new(&result)
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| e.len() <= 16)
            .map(|e| e.trim_end_matches([' ', '.']))
            .filter(|e| !e.is_empty())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let max_stem = 200usize.saturating_sub(ext.len());
        let mut prefix = String::new();
        for ch in result.chars() {
            if prefix.len() + ch.len_utf8() > max_stem {
                break;
            }
            prefix.push(ch);
        }
        let trimmed_prefix = prefix.trim_end_matches([' ', '.']);
        if ext.is_empty() {
            result = if trimmed_prefix.is_empty() || trimmed_prefix.chars().all(|c| c == '_') {
                "download.bin".to_string()
            } else {
                trimmed_prefix.to_string()
            };
        } else {
            let safe_prefix =
                if trimmed_prefix.is_empty() || trimmed_prefix.chars().all(|c| c == '_') {
                    "download"
                } else {
                    trimmed_prefix
                };
            result = format!("{safe_prefix}{ext}");
        }
        result = result.trim_end_matches([' ', '.']).to_string();
        if result.is_empty() {
            result = "download.bin".to_string();
        }
    }

    result
}

/// Writes a Windows NTFS Mark-of-the-Web (`Zone.Identifier`) Alternate Data Stream
/// so Windows SmartScreen & Defender treat downloaded files as Internet-originated (`ZoneId=3`).
pub fn write_motw(path: &Path, source_url: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsString;
        let mut ads_path = OsString::from(path.as_os_str());
        ads_path.push(":Zone.Identifier");

        let clean_url: String = source_url
            .chars()
            .filter(|&c| c != '\r' && c != '\n' && (c as u32) >= 0x20)
            .take(2048)
            .collect();

        let body = if clean_url.starts_with("http://") || clean_url.starts_with("https://") {
            format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={clean_url}\r\n")
        } else {
            "[ZoneTransfer]\r\nZoneId=3\r\n".to_string()
        };

        let _ = std::fs::write(ads_path, body);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (path, source_url);
    }
}

pub const PRIVATE_PROFILE_PREFIX: &str = "AetherBrowserPrivate-";

/// Formats an ephemeral private profile folder name encoding the owning process PID:
/// `AetherBrowserPrivate-<pid>-<uuid>`.
#[allow(dead_code)]
pub fn format_private_profile_dir_name(pid: u32, id: uuid::Uuid) -> String {
    format!("{PRIVATE_PROFILE_PREFIX}{pid}-{id}")
}

/// Extracts the owning process PID from a `AetherBrowserPrivate-<pid>-<uuid>` folder name,
/// returning `None` for legacy non-PID names or malformed entries.
pub fn parse_private_profile_pid(folder_name: &str) -> Option<u32> {
    let rest = folder_name.strip_prefix(PRIVATE_PROFILE_PREFIX)?;
    let (pid_str, uuid_part) = rest.split_once('-')?;
    if pid_str.is_empty() || !pid_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if uuid::Uuid::parse_str(uuid_part).is_err() {
        return None;
    }
    pid_str.parse::<u32>().ok().filter(|&p| p > 0)
}

/// Determines whether an `AetherBrowserPrivate-*` directory in `%TEMP%` belongs to a dead
/// process and is safe to delete.
pub fn should_sweep_private_profile_dir(
    folder_name: &str,
    live_pids: &std::collections::HashSet<u32>,
    any_other_aether_running: bool,
) -> bool {
    if !folder_name.starts_with(PRIVATE_PROFILE_PREFIX) {
        return false;
    }
    if let Some(pid) = parse_private_profile_pid(folder_name) {
        !live_pids.contains(&pid)
    } else {
        !any_other_aether_running
    }
}

/// Collects candidate `AetherBrowserPrivate-*` subdirectories inside `dir` without spawning an OS
/// process scan. Returns empty when no private profile directories exist.
fn collect_private_profile_candidates(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with(PRIVATE_PROFILE_PREFIX) {
            let path = entry.path();
            if path.is_dir() {
                candidates.push((name_str.into_owned(), path));
            }
        }
    }
    candidates
}

/// Removes stale `%TEMP%\AetherBrowserPrivate-*` directories left behind by dead processes.
/// Short-circuits before running any `sysinfo` OS process scan when no candidate directories exist.
pub fn sweep_orphan_private_profiles() -> usize {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

    let temp_dir = std::env::temp_dir();
    let candidates = collect_private_profile_candidates(&temp_dir);
    if candidates.is_empty() {
        return 0;
    }

    let current_pid = std::process::id();
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let mut live_pids = std::collections::HashSet::new();
    let mut any_other_aether_running = false;
    for (pid, proc_info) in sys.processes() {
        let p = pid.as_u32();
        live_pids.insert(p);
        if p != current_pid
            && proc_info
                .name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("aether-browser")
        {
            any_other_aether_running = true;
        }
    }

    let mut removed = 0usize;
    for (name_str, path) in candidates {
        if should_sweep_private_profile_dir(&name_str, &live_pids, any_other_aether_running)
            && std::fs::remove_dir_all(&path).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

/// Returns `true` when `pid` is eligible to be assigned to the WebView2 `CpuLimiter` Job Object.
/// Always excludes `0` and the host Rust UI process (`host_pid`) so browser chrome stays responsive.
pub fn is_cpu_limiter_eligible_pid(pid: u32, host_pid: u32) -> bool {
    pid != 0 && pid != host_pid
}

#[cfg(windows)]
pub(crate) fn to_wide_os(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = s.encode_wide().collect();
    wide.push(0);
    wide
}

#[cfg(windows)]
pub(crate) fn to_wide_str(s: &str) -> Vec<u16> {
    to_wide_os(std::ffi::OsStr::new(s))
}

/// Filters candidate PIDs for safe background working-set trimming or EcoQoS:
/// explicitly excludes `0`, `host_pid` (`aether-browser.exe`), any PID in `skip_pids`
/// (e.g., active tab, Chrome UI, GPU process), and duplicates while preserving order.
pub fn filter_trimmable_pids_excluding_host(
    pids: &[u32],
    skip_pids: &[u32],
    host_pid: u32,
) -> Vec<u32> {
    let mut seen = std::collections::HashSet::with_capacity(pids.len());
    let mut out = Vec::with_capacity(pids.len());
    for &pid in pids {
        if pid == 0 || pid == host_pid || skip_pids.contains(&pid) {
            continue;
        }
        if seen.insert(pid) {
            out.push(pid);
        }
    }
    out
}

/// Filters candidate PIDs for safe working-set trimming, excluding `0`, `std::process::id()`
/// (host `aether-browser.exe`), and any PID in `skip_pids`.
pub fn filter_trimmable_pids(pids: &[u32], skip_pids: &[u32]) -> Vec<u32> {
    filter_trimmable_pids_excluding_host(pids, skip_pids, std::process::id())
}

#[cfg(target_os = "windows")]
mod win {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;

    const JOB_OBJECT_CPU_RATE_CONTROL_INFORMATION_CLASS: u32 = 15;
    const JOB_OBJECT_CPU_RATE_CONTROL_ENABLE: u32 = 0x0000_0001;
    const JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP: u32 = 0x0000_0004;

    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_SET_QUOTA: u32 = 0x0100;
    pub(crate) const PROCESS_SET_INFORMATION: u32 = 0x0200;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const SW_SHOWNORMAL: i32 = 1;

    pub(crate) const PROCESS_INFORMATION_CLASS_POWER_THROTTLING: u32 = 4;
    pub(crate) const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
    pub(crate) const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x0000_0001;
    pub(crate) const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    pub(crate) const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;

    #[repr(C)]
    pub(crate) struct ProcessPowerThrottlingState {
        pub version: u32,
        pub control_mask: u32,
        pub state_mask: u32,
    }

    #[repr(C)]
    struct JobObjectCpuRateControlInformation {
        control_flags: u32,
        cpu_rate: u32,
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

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *const c_void, lp_name: *const u16) -> Handle;
        fn SetInformationJobObject(
            h_job: Handle,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: Handle, h_process: Handle) -> i32;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32)
            -> Handle;
        fn CloseHandle(h_object: Handle) -> i32;
        fn SetProcessWorkingSetSizeEx(
            h_process: Handle,
            dw_minimum_working_set_size: usize,
            dw_maximum_working_set_size: usize,
            flags: u32,
        ) -> i32;
        fn K32GetProcessMemoryInfo(
            process: Handle,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
        fn SetProcessInformation(
            h_process: Handle,
            process_information_class: u32,
            process_information: *const c_void,
            process_information_size: u32,
        ) -> i32;
        fn SetPriorityClass(h_process: Handle, dw_priority_class: u32) -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
    }

    const COINIT_APARTMENTTHREADED: u32 = 0x2;

    struct ComInitGuard(bool);

    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Matches the successful `CoInitializeEx` call made on this thread.
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: Handle,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
        fn ILCreateFromPathW(psz_path: *const u16) -> *mut c_void;
        fn SHOpenFolderAndSelectItems(
            pidl_folder: *const c_void,
            cidl: u32,
            apidl: *const *const c_void,
            dw_flags: u32,
        ) -> i32;
        fn ILFree(pidl: *mut c_void);
    }

    /// `Send` wrapper for the Win32 Job Object handle owned solely by `CpuLimiter`.
    struct SendJobHandle(Handle);

    // SAFETY: Win32 Job Object handles are kernel handles usable from any thread when
    // synchronized by `Mutex<CpuLimiter>`, and `CpuLimiter` exclusively owns and closes it.
    unsafe impl Send for SendJobHandle {}

    /// Win32 Job Object hard CPU rate capper for WebView2 child processes (explicitly excluding
    /// the host Rust UI process so window chrome and event handling stay responsive under load).
    pub struct CpuLimiter {
        job: SendJobHandle,
        assigned_pids: HashSet<u32>,
        current_percent: u32,
    }

    impl CpuLimiter {
        pub fn new() -> Self {
            // SAFETY: Creates an unnamed Win32 Job Object owned exclusively by `CpuLimiter`.
            let job = unsafe { CreateJobObjectW(null(), null()) };
            Self {
                job: SendJobHandle(job),
                assigned_pids: HashSet::new(),
                current_percent: 100,
            }
        }

        /// Assigns a child process PID to the Job Object (excluding `0` and the host Rust PID;
        /// records PID only when Win32 assignment succeeds).
        pub fn assign_pid(&mut self, pid: u32) {
            if self.job.0.is_null()
                || !super::is_cpu_limiter_eligible_pid(pid, std::process::id())
                || self.assigned_pids.contains(&pid)
            {
                return;
            }
            // SAFETY: Opens `pid` with quota/terminate rights, assigns it to our valid Job Object
            // handle, and immediately closes the temporary process handle.
            unsafe {
                let proc_h = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
                if !proc_h.is_null() {
                    let ok = AssignProcessToJobObject(self.job.0, proc_h) != 0;
                    let _ = CloseHandle(proc_h);
                    if ok {
                        self.assigned_pids.insert(pid);
                    }
                }
            }
        }

        pub fn assign_pids(&mut self, pids: &[u32]) {
            // Prune exited PIDs so OS PID reuse never skips Job Object assignment.
            self.assigned_pids.retain(|&p| pids.contains(&p));
            for &pid in pids {
                self.assign_pid(pid);
            }
        }

        #[cfg(test)]
        pub(super) fn assigned_count(&self) -> usize {
            self.assigned_pids.len()
        }

        /// Sets hard CPU cap percentage (10..=100; 100 or `enabled == false` disables the cap).
        pub fn set_limit(&mut self, enabled: bool, percent: u32) -> bool {
            if self.job.0.is_null() {
                return false;
            }
            let clamped = percent.clamp(10, 100);
            let effective = if enabled && clamped < 100 {
                clamped
            } else {
                100
            };
            if effective == self.current_percent {
                return true;
            }

            let info = if effective < 100 {
                JobObjectCpuRateControlInformation {
                    control_flags: JOB_OBJECT_CPU_RATE_CONTROL_ENABLE
                        | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
                    cpu_rate: effective * 100,
                }
            } else {
                JobObjectCpuRateControlInformation {
                    control_flags: 0,
                    cpu_rate: 0,
                }
            };

            // SAFETY: `self.job.0` is a valid owned Job Object handle and `info` is a properly
            // sized `#[repr(C)]` `JobObjectCpuRateControlInformation` struct.
            let ok = unsafe {
                SetInformationJobObject(
                    self.job.0,
                    JOB_OBJECT_CPU_RATE_CONTROL_INFORMATION_CLASS,
                    (&info as *const JobObjectCpuRateControlInformation).cast::<c_void>(),
                    std::mem::size_of::<JobObjectCpuRateControlInformation>() as u32,
                ) != 0
            };
            if ok {
                self.current_percent = effective;
            }
            ok
        }
    }

    impl Default for CpuLimiter {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Drop for CpuLimiter {
        fn drop(&mut self) {
            if !self.job.0.is_null() {
                // SAFETY: Closes the Job Object handle exclusively owned by this `CpuLimiter`.
                unsafe {
                    let _ = CloseHandle(self.job.0);
                }
                self.job.0 = null_mut();
            }
        }
    }

    /// Reads the current working-set size in bytes for an open process handle.
    ///
    /// # Safety
    /// `proc_h` must be a valid open process handle with `PROCESS_QUERY_LIMITED_INFORMATION`.
    unsafe fn read_working_set_bytes(proc_h: Handle) -> Option<usize> {
        let mut pmc: ProcessMemoryCounters = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        if K32GetProcessMemoryInfo(proc_h, &mut pmc, pmc.cb) != 0 {
            Some(pmc.WorkingSetSize)
        } else {
            None
        }
    }

    /// Enables or disables Windows EcoQoS (`ProcessPowerThrottling` ExecutionSpeed)
    /// and `BELOW_NORMAL_PRIORITY_CLASS` (vs `NORMAL_PRIORITY_CLASS`) on a process PID.
    #[allow(dead_code)]
    pub fn set_process_eco_qos(pid: u32, enable_eco: bool) -> bool {
        if pid == 0 {
            return false;
        }
        // SAFETY: Opens `pid` for `PROCESS_SET_INFORMATION`, applies `ProcessPowerThrottling`
        // and priority class via properly sized `#[repr(C)]` structs, and closes the handle.
        unsafe {
            let proc_h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
            if proc_h.is_null() {
                return false;
            }
            let state = ProcessPowerThrottlingState {
                version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                state_mask: if enable_eco {
                    PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                } else {
                    0
                },
            };
            let qos_ok = SetProcessInformation(
                proc_h,
                PROCESS_INFORMATION_CLASS_POWER_THROTTLING,
                (&state as *const ProcessPowerThrottlingState).cast::<c_void>(),
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            ) != 0;
            let prio_class = if enable_eco {
                BELOW_NORMAL_PRIORITY_CLASS
            } else {
                NORMAL_PRIORITY_CLASS
            };
            let prio_ok = SetPriorityClass(proc_h, prio_class) != 0;
            let _ = CloseHandle(proc_h);
            qos_ok && prio_ok
        }
    }

    /// Trims unused working-set RAM pages for the given PIDs (excluding `std::process::id()`,
    /// `0`, and `skip_pids`) immediately and returns `(trimmed_process_count, measured_freed_kb)`.
    pub fn trim_process_memory_filtered_with_delta(
        pids: &[u32],
        skip_pids: &[u32],
    ) -> (usize, u64) {
        let safe_pids = super::filter_trimmable_pids(pids, skip_pids);
        let mut trimmed = 0usize;
        let mut freed_bytes: u64 = 0;
        for pid in safe_pids {
            // SAFETY: Opens each filtered child PID, trims its working set, reads before/after
            // counters via `read_working_set_bytes`, and closes the temporary handle.
            unsafe {
                let proc_h = OpenProcess(
                    PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                    0,
                    pid,
                );
                if !proc_h.is_null() {
                    let before = read_working_set_bytes(proc_h);
                    if SetProcessWorkingSetSizeEx(proc_h, usize::MAX, usize::MAX, 0) != 0 {
                        trimmed += 1;
                        if let (Some(b), Some(a)) = (before, read_working_set_bytes(proc_h)) {
                            freed_bytes = freed_bytes.saturating_add(b.saturating_sub(a) as u64);
                        }
                    }
                    let _ = CloseHandle(proc_h);
                }
            }
        }
        (trimmed, freed_bytes / 1024)
    }

    /// Trims unused working-set RAM pages for the given PIDs (excluding `std::process::id()`,
    /// `0`, and `skip_pids`) immediately.
    #[allow(dead_code)]
    pub fn trim_process_memory_filtered(pids: &[u32], skip_pids: &[u32]) -> usize {
        trim_process_memory_filtered_with_delta(pids, skip_pids).0
    }

    /// Trims unused working-set RAM pages for the given PIDs immediately (always excluding
    /// host `std::process::id()`) and returns `(trimmed_process_count, measured_freed_kb)`.
    pub fn trim_process_memory_with_delta(pids: &[u32]) -> (usize, u64) {
        trim_process_memory_filtered_with_delta(pids, &[])
    }

    /// Trims unused working-set RAM pages for the given PIDs immediately (always excluding
    /// host `std::process::id()`).
    #[allow(dead_code)]
    pub fn trim_process_memory(pids: &[u32]) -> usize {
        trim_process_memory_filtered_with_delta(pids, &[]).0
    }

    /// Opens a file with its registered Windows handler via native `ShellExecuteW` (never `cmd /C`).
    pub fn open_file_safely(path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Err("File does not exist".into());
        }
        let op_w = super::to_wide_str("open");
        let file_w = super::to_wide_os(path.as_os_str());
        // SAFETY: `op_w` and `file_w` are null-terminated UTF-16 buffers valid for `ShellExecuteW`.
        let res = unsafe {
            ShellExecuteW(
                null_mut(),
                op_w.as_ptr(),
                file_w.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if res > 32 {
            Ok(())
        } else {
            Err(format!("ShellExecuteW failed with code {res}"))
        }
    }

    /// Reveals and highlights a file in Windows Explorer via `SHOpenFolderAndSelectItems`
    /// (zero shell/command-line parsing, immune to metacharacters).
    pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Err("File does not exist".into());
        }
        // SAFETY: Initializes STA COM on the current thread; `ComInitGuard` balances with `CoUninitialize`.
        let hr_init = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED) };
        let _com_guard = ComInitGuard(hr_init >= 0);
        let path_w = super::to_wide_os(path.as_os_str());
        // SAFETY: `path_w` is null-terminated UTF-16; any non-null PIDL from `ILCreateFromPathW`
        // is freed via `ILFree` immediately after `SHOpenFolderAndSelectItems`.
        unsafe {
            let pidl = ILCreateFromPathW(path_w.as_ptr());
            if !pidl.is_null() {
                let hr = SHOpenFolderAndSelectItems(pidl, 0, null(), 0);
                ILFree(pidl);
                if hr >= 0 {
                    return Ok(());
                }
            }
        }
        // Safe fallback: open parent directory via ShellExecuteW
        if let Some(parent) = path.parent() {
            return open_file_safely(parent);
        }
        Err("Failed to reveal file in Explorer".into())
    }
}

#[cfg(not(target_os = "windows"))]
mod win {
    use std::path::Path;

    pub struct CpuLimiter {
        current_percent: u32,
    }

    impl CpuLimiter {
        pub fn new() -> Self {
            Self {
                current_percent: 100,
            }
        }
        pub fn assign_pid(&mut self, _pid: u32) {}
        pub fn assign_pids(&mut self, _pids: &[u32]) {}
        pub fn set_limit(&mut self, enabled: bool, percent: u32) -> bool {
            let clamped = percent.clamp(10, 100);
            self.current_percent = if enabled && clamped < 100 {
                clamped
            } else {
                100
            };
            true
        }
    }

    impl Default for CpuLimiter {
        fn default() -> Self {
            Self::new()
        }
    }

    #[allow(dead_code)]
    pub fn set_process_eco_qos(_pid: u32, _enable_eco: bool) -> bool {
        false
    }

    pub fn trim_process_memory_filtered_with_delta(
        _pids: &[u32],
        _skip_pids: &[u32],
    ) -> (usize, u64) {
        (0, 0)
    }

    #[allow(dead_code)]
    pub fn trim_process_memory_filtered(_pids: &[u32], _skip_pids: &[u32]) -> usize {
        0
    }

    pub fn trim_process_memory_with_delta(_pids: &[u32]) -> (usize, u64) {
        (0, 0)
    }

    pub fn trim_process_memory(_pids: &[u32]) -> usize {
        0
    }

    pub fn open_file_safely(_path: &Path) -> Result<(), String> {
        Err("Unsupported platform".into())
    }

    pub fn reveal_in_explorer(_path: &Path) -> Result<(), String> {
        Err("Unsupported platform".into())
    }
}

pub use win::{open_file_safely, reveal_in_explorer, trim_process_memory_with_delta, CpuLimiter};
#[allow(unused_imports)]
pub use win::{
    set_process_eco_qos, trim_process_memory, trim_process_memory_filtered,
    trim_process_memory_filtered_with_delta,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_rlo_traversal_metachars_and_reserved_names() {
        assert_eq!(sanitize_filename("../../evil&calc.exe"), "evil_calc.exe");
        assert_eq!(
            sanitize_filename("invoice\u{202E}fdp.exe"),
            "invoicefdp.exe"
        );
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename("CON.tar.gz"), "_CON.tar.gz");
        assert_eq!(sanitize_filename("lpt1.tar.bz2"), "_lpt1.tar.bz2");
        assert_eq!(sanitize_filename("CONIN$"), "CONIN_");
        assert_eq!(sanitize_filename("conout$.log"), "conout_.log");
        assert!(WINDOWS_RESERVED_NAMES.contains(&"CONIN$"));
        assert!(WINDOWS_RESERVED_NAMES.contains(&"CONOUT$"));
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("   ...  "), "download.bin");

        let dotted_long = format!("{}...   tail", "a".repeat(198));
        let sanitized = sanitize_filename(&dotted_long);
        assert!(!sanitized.ends_with('.'));
        assert!(!sanitized.ends_with(' '));
        assert!(sanitized.len() <= 200);

        let dotted_ext_long = format!("{}...   .tar.gz", "a".repeat(195));
        let sanitized_ext = sanitize_filename(&dotted_ext_long);
        assert!(!sanitized_ext.contains(" .gz"));
        assert!(!sanitized_ext.contains("..gz"));
        assert!(sanitized_ext.ends_with(".gz"));
        assert!(sanitized_ext.len() <= 200);
    }

    #[test]
    fn private_profile_pid_encoding_sweeps_dead_pids_only() {
        let id = uuid::Uuid::new_v4();
        let dir_name = format_private_profile_dir_name(4242, id);
        assert_eq!(parse_private_profile_pid(&dir_name), Some(4242));
        assert_eq!(
            parse_private_profile_pid(&format!("AetherBrowserPrivate-{id}")),
            None
        );

        let mut live = std::collections::HashSet::new();
        live.insert(4242);
        assert!(!should_sweep_private_profile_dir(&dir_name, &live, true));
        assert!(should_sweep_private_profile_dir(
            &format_private_profile_dir_name(9999, id),
            &live,
            true
        ));
        assert!(!should_sweep_private_profile_dir(
            &format!("AetherBrowserPrivate-{id}"),
            &live,
            true
        ));
        assert!(should_sweep_private_profile_dir(
            &format!("AetherBrowserPrivate-{id}"),
            &live,
            false
        ));
    }

    #[test]
    fn sweep_orphan_private_profiles_never_matches_persistent_web_profiles() {
        let empty_live = std::collections::HashSet::new();
        for protected in [
            "WebView2Profile",
            "WebView2Profiles",
            "Profiles",
            "shared-tabs",
            "shared_direct",
            "shared_tunneled",
            "direct",
            "tunneled",
            "persist_personal",
            "persist_work",
            "persist_chrome",
            "WV2Profile_ws-default",
            "AetherBrowser",
        ] {
            assert!(
                !should_sweep_private_profile_dir(protected, &empty_live, false),
                "private sweeper must never match persistent dir {protected}"
            );
            assert!(
                !should_sweep_private_profile_dir(protected, &empty_live, true),
                "private sweeper must never match persistent dir {protected}"
            );
        }
    }

    #[test]
    fn filter_trimmable_pids_excludes_host_zero_and_skip_list() {
        let host = std::process::id();
        let filtered = filter_trimmable_pids(&[0, host, 101, 202, 101, 303, 404], &[202, 404]);
        assert_eq!(filtered, vec![101, 303]);

        let synthetic = filter_trimmable_pids_excluding_host(&[0, 500, 501, 502, 501], &[502], 500);
        assert_eq!(synthetic, vec![501]);

        let (trimmed, freed_kb) = trim_process_memory_filtered_with_delta(&[0, host], &[]);
        assert_eq!(trimmed, 0);
        assert_eq!(freed_kb, 0);
        assert_eq!(trim_process_memory(&[0, host]), 0);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn eco_qos_rejects_pid_zero_and_matches_win32_struct_layout() {
        use windows::Win32::System::Threading::{
            ProcessPowerThrottling, BELOW_NORMAL_PRIORITY_CLASS as WIN_BELOW_NORMAL,
            NORMAL_PRIORITY_CLASS as WIN_NORMAL,
            PROCESS_POWER_THROTTLING_CURRENT_VERSION as WIN_VER,
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED as WIN_EXEC_SPEED,
            PROCESS_POWER_THROTTLING_STATE as WIN_STATE, PROCESS_SET_INFORMATION as WIN_SET_INFO,
        };

        assert!(!set_process_eco_qos(0, true));
        assert!(!set_process_eco_qos(0, false));

        assert_eq!(
            std::mem::size_of::<win::ProcessPowerThrottlingState>(),
            std::mem::size_of::<WIN_STATE>()
        );
        assert_eq!(
            std::mem::align_of::<win::ProcessPowerThrottlingState>(),
            std::mem::align_of::<WIN_STATE>()
        );
        assert_eq!(
            win::PROCESS_INFORMATION_CLASS_POWER_THROTTLING,
            ProcessPowerThrottling.0 as u32
        );
        assert_eq!(win::PROCESS_POWER_THROTTLING_CURRENT_VERSION, WIN_VER);
        assert_eq!(
            win::PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            WIN_EXEC_SPEED
        );
        assert_eq!(win::BELOW_NORMAL_PRIORITY_CLASS, WIN_BELOW_NORMAL.0);
        assert_eq!(win::NORMAL_PRIORITY_CLASS, WIN_NORMAL.0);
        assert_eq!(win::PROCESS_SET_INFORMATION, WIN_SET_INFO.0);
    }

    #[test]
    fn cpu_limiter_excludes_host_pid_and_orphan_sweeper_short_circuits_empty_dir() {
        let host = std::process::id();
        assert!(!is_cpu_limiter_eligible_pid(0, host));
        assert!(!is_cpu_limiter_eligible_pid(host, host));
        assert!(is_cpu_limiter_eligible_pid(
            host.wrapping_add(1).max(1),
            host
        ));

        #[cfg(target_os = "windows")]
        {
            let mut limiter = CpuLimiter::new();
            assert_eq!(limiter.assigned_count(), 0);
            limiter.assign_pid(host);
            assert_eq!(limiter.assigned_count(), 0);
            limiter.assign_pids(&[0, host]);
            assert_eq!(limiter.assigned_count(), 0);
        }

        // Empty temp subdir produces zero private profile candidates (short-circuit path).
        let probe =
            std::env::temp_dir().join(format!("aether-sweep-empty-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&probe).unwrap();
        assert!(collect_private_profile_candidates(&probe).is_empty());
        let child = probe.join(format_private_profile_dir_name(99999, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&child).unwrap();
        assert_eq!(collect_private_profile_candidates(&probe).len(), 1);
        let _ = std::fs::remove_dir_all(&probe);
    }
}
