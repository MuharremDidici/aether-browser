#[cfg(windows)]
mod imp {
    use crate::telemetry::pdh_parse::{
        aggregate_pdh_gpu_samples_utf16, aggregate_pdh_vram_samples_mb_utf16,
    };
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

    pub(in crate::telemetry) struct PdhGpuMonitor {
        query: usize,
        engine_counter: usize,
        vram_counter: usize,
        initialized: bool,
        has_baseline: bool,
        last_sample_at: Option<std::time::Instant>,
        cached_sample: (f32, f64),
        scratch: Vec<PDH_FMT_COUNTERVALUE_ITEM_W>,
    }

    const PDH_MIN_SAMPLE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(4);

    // SAFETY: `PdhGpuMonitor` owns its PDH query/counter handles and scratch buffer exclusively
    // and is only accessed via `&mut self`.
    unsafe impl Send for PdhGpuMonitor {}

    impl PdhGpuMonitor {
        pub(in crate::telemetry) fn new() -> Self {
            Self {
                query: 0,
                engine_counter: 0,
                vram_counter: 0,
                initialized: false,
                has_baseline: false,
                last_sample_at: None,
                cached_sample: (0.0, 0.0),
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

            for attempt in 0..2 {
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
                if read_status == PDH_MORE_DATA && attempt == 0 && actual_buf_size > 0 {
                    buf_size = actual_buf_size;
                    continue;
                }
                if read_status != 0 || item_count == 0 {
                    return 0;
                }
                return (item_count as usize).min(self.scratch.len());
            }
            0
        }

        /// Samples `(gpu_usage_pct, dedicated_vram_mb)` for `tracked_pids` in a single PDH
        /// query collection, filtering PIDs directly on raw UTF-16 slices with zero String allocations.
        pub(in crate::telemetry) fn sample_for_pids(
            &mut self,
            tracked_pids: &HashSet<u32>,
        ) -> (f32, f64) {
            if tracked_pids.len() <= 1 {
                self.cached_sample = (0.0, 0.0);
                return (0.0, 0.0);
            }
            if let Some(last) = self.last_sample_at {
                if last.elapsed() < PDH_MIN_SAMPLE_INTERVAL {
                    return self.cached_sample;
                }
            }
            if !self.ensure_initialized() {
                return (0.0, 0.0);
            }
            let hquery = PDH_HQUERY(self.query as *mut c_void);
            // SAFETY: `hquery` is a valid open PDH query handle.
            if unsafe { PdhCollectQueryData(hquery) } != 0 {
                return (0.0, 0.0);
            }
            self.last_sample_at = Some(std::time::Instant::now());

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

            self.cached_sample = (gpu_usage_pct, vram_mb);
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
    pub(in crate::telemetry) fn cached_dxgi_adapter_name() -> Option<String> {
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
mod imp {
    use std::collections::HashSet;

    pub(in crate::telemetry) struct PdhGpuMonitor;

    impl PdhGpuMonitor {
        pub(in crate::telemetry) fn new() -> Self {
            Self
        }

        pub(in crate::telemetry) fn sample_for_pids(
            &mut self,
            _tracked_pids: &HashSet<u32>,
        ) -> (f32, f64) {
            (0.0, 0.0)
        }
    }

    pub(in crate::telemetry) fn cached_dxgi_adapter_name() -> Option<String> {
        None
    }
}

pub(super) use imp::{cached_dxgi_adapter_name, PdhGpuMonitor};
