use super::round_tenths;
use std::collections::{HashMap, HashSet};

const PDH_DEFAULT_ENGINE_3D_UTF16: &[u16] = &[b'3' as u16, b'D' as u16];

/// Parses the `pid_<N>_` prefix directly from a raw UTF-16 PDH instance name slice
/// (e.g. `pid_12345_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D` or
/// `pid_12345_luid_0x00000000_0x00012345_phys_0`) with zero heap allocations.
pub(super) fn parse_pdh_pid_utf16(wide: &[u16]) -> Option<u32> {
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
pub(super) fn parse_pdh_gpu_engine_type_utf16(wide: &[u16]) -> &[u16] {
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
pub(super) fn aggregate_pdh_gpu_samples_utf16<'a, I>(tracked_pids: &HashSet<u32>, samples: I) -> f32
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
pub(super) fn aggregate_pdh_vram_samples_mb_utf16<'a, I>(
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
