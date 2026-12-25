#[cfg(windows)]
mod imp {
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
        _shared_commit_usage: usize,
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
    pub(in crate::telemetry) fn query_private_working_set_bytes(pid: u32) -> Option<u64> {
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
mod imp {
    pub(in crate::telemetry) fn query_private_working_set_bytes(_pid: u32) -> Option<u64> {
        None
    }
}

pub(super) use imp::query_private_working_set_bytes;
