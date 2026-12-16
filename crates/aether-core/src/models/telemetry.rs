use serde::{Deserialize, Serialize};

fn default_cpu_limit_percent() -> u32 {
    100
}

fn default_ram_limit_mb() -> u64 {
    4096
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EcoMode {
    Performance,
    Balanced,
    #[default]
    Eco,
    UltraEco,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceLimiterConfig {
    #[serde(default)]
    pub cpu_limit_enabled: bool,
    #[serde(default = "default_cpu_limit_percent")]
    pub cpu_limit_percent: u32,
    #[serde(default)]
    pub ram_limit_enabled: bool,
    #[serde(default = "default_ram_limit_mb")]
    pub ram_limit_mb: u64,
    #[serde(default)]
    pub ram_hard_limit: bool,
    #[serde(default)]
    pub network_limit_enabled: bool,
    #[serde(default)]
    pub network_download_kbps: u64,
    #[serde(default)]
    pub network_upload_kbps: u64,
}

impl Default for ResourceLimiterConfig {
    fn default() -> Self {
        Self {
            cpu_limit_enabled: false,
            cpu_limit_percent: default_cpu_limit_percent(),
            ram_limit_enabled: false,
            ram_limit_mb: default_ram_limit_mb(),
            ram_hard_limit: false,
            network_limit_enabled: false,
            network_download_kbps: 0,
            network_upload_kbps: 0,
        }
    }
}

impl ResourceLimiterConfig {
    pub fn clamped(mut self) -> Self {
        self.cpu_limit_percent = self.cpu_limit_percent.clamp(10, 100);
        self.ram_limit_mb = self.ram_limit_mb.clamp(256, 16_384);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EcoPolicy {
    pub mode: EcoMode,
    pub hibernate_after_minutes: u32,
    pub throttle_background_tabs: bool,
    pub background_frame_rate: u32,
    pub block_heavy_media: bool,
    pub hardware_acceleration: bool,
    pub aggressive_gc: bool,
    pub suspend_audioless_background_media: bool,
    #[serde(default)]
    pub try_suspend_delay_secs: u64,
    #[serde(default)]
    pub memory_trim_enabled: bool,
    #[serde(default)]
    pub memory_usage_target_low: bool,
    #[serde(default)]
    pub reduce_motion: bool,
}

impl EcoPolicy {
    pub fn for_mode(mode: EcoMode) -> Self {
        match mode {
            EcoMode::Performance => Self {
                mode,
                hibernate_after_minutes: 0,
                throttle_background_tabs: false,
                background_frame_rate: 60,
                block_heavy_media: false,
                hardware_acceleration: true,
                aggressive_gc: false,
                suspend_audioless_background_media: false,
                try_suspend_delay_secs: 0,
                memory_trim_enabled: false,
                memory_usage_target_low: false,
                reduce_motion: false,
            },
            EcoMode::Balanced => Self {
                mode,
                hibernate_after_minutes: 15,
                throttle_background_tabs: true,
                background_frame_rate: 15,
                block_heavy_media: false,
                hardware_acceleration: true,
                aggressive_gc: false,
                suspend_audioless_background_media: true,
                try_suspend_delay_secs: 30,
                memory_trim_enabled: true,
                memory_usage_target_low: false,
                reduce_motion: false,
            },
            EcoMode::Eco => Self {
                mode,
                hibernate_after_minutes: 5,
                throttle_background_tabs: true,
                background_frame_rate: 5,
                block_heavy_media: false,
                hardware_acceleration: true,
                aggressive_gc: true,
                suspend_audioless_background_media: true,
                try_suspend_delay_secs: 10,
                memory_trim_enabled: true,
                memory_usage_target_low: true,
                reduce_motion: false,
            },
            EcoMode::UltraEco => Self {
                mode,
                hibernate_after_minutes: 2,
                throttle_background_tabs: true,
                background_frame_rate: 1,
                block_heavy_media: true,
                hardware_acceleration: true,
                aggressive_gc: true,
                suspend_audioless_background_media: true,
                try_suspend_delay_secs: 5,
                memory_trim_enabled: true,
                memory_usage_target_low: true,
                reduce_motion: true,
            },
        }
    }
}

impl Default for EcoPolicy {
    fn default() -> Self {
        Self::for_mode(EcoMode::Eco)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetric {
    pub pid: u32,
    #[serde(rename = "type")]
    pub proc_type: String,
    pub name: String,
    pub cpu_percent: f32,
    #[serde(rename = "memoryKB", alias = "memoryKb")]
    pub memory_kb: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_title: Option<String>,
}

/// Real DXGI VRAM + PDH GPU engine utilization snapshot for the browser process tree.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuTelemetry {
    #[serde(rename = "gpuMemoryMB", alias = "gpuMemoryMb")]
    pub gpu_memory_mb: f64,
    pub gpu_usage_pct: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_adapter_name: Option<String>,
}

/// Aggregated process & resource telemetry snapshot.
///
/// Note: `gpu_cpu_percent` (`gpuCpuPercent` / `gpuProcessCpuPercent`) reports Chromium's
/// GPU-process CPU usage percentage, while `gpu_usage_pct` / `gpu_vram_mb` / `gpu_adapter_name`
/// report OS-level Windows PDH GPU engine utilization and DXGI per-process dedicated VRAM.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMetrics {
    pub timestamp: u64,
    pub total_cpu_percent: f32,
    #[serde(rename = "totalMemoryMB", alias = "totalMemoryMb")]
    pub total_memory_mb: u64,
    #[serde(rename = "gpuMemoryMB", alias = "gpuMemoryMb")]
    pub gpu_memory_mb: u64,
    /// Chromium GPU-process CPU usage percentage (not DXGI shader occupancy).
    #[serde(alias = "gpuProcessCpuPercent")]
    pub gpu_cpu_percent: f32,
    /// Real DXGI per-process dedicated VRAM usage in MB.
    #[serde(default, rename = "gpuVramMB", alias = "gpuVramMb")]
    pub gpu_vram_mb: f64,
    /// Real PDH GPU 3D/Video/Compute engine utilization % for tracked browser PIDs.
    #[serde(default)]
    pub gpu_usage_pct: f32,
    /// Primary DXGI hardware adapter description when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_adapter_name: Option<String>,
    pub active_tab_count: usize,
    pub hibernated_tab_count: usize,
    #[serde(
        rename = "estimatedMemorySavedMB",
        alias = "estimatedMemorySavedMb",
        alias = "estimatedRamSavedMb",
        alias = "ramSavedMb"
    )]
    pub estimated_memory_saved_mb: u64,
    pub estimated_cpu_saved_percent: f32,
    pub eco_mode: EcoMode,
    pub processes: Vec<ProcessMetric>,
}

impl SystemMetrics {
    /// Returns Chromium GPU-process CPU usage percentage (not DXGI shader occupancy).
    pub fn gpu_process_cpu_percent(&self) -> f32 {
        self.gpu_cpu_percent
    }

    /// Returns estimated RAM saved in megabytes from hibernated tabs and adblocking.
    pub fn estimated_ram_saved_mb(&self) -> f64 {
        self.estimated_memory_saved_mb as f64
    }

    /// Returns typed DXGI/PDH GPU telemetry derived from this snapshot.
    pub fn gpu_telemetry(&self) -> GpuTelemetry {
        GpuTelemetry {
            gpu_memory_mb: if self.gpu_vram_mb > 0.0 {
                self.gpu_vram_mb
            } else {
                self.gpu_memory_mb as f64
            },
            gpu_usage_pct: self.gpu_usage_pct,
            gpu_adapter_name: self.gpu_adapter_name.clone(),
        }
    }
}

impl Serialize for SystemMetrics {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let field_count = 15 + usize::from(self.gpu_adapter_name.is_some());
        let mut st = serializer.serialize_struct("SystemMetrics", field_count)?;
        st.serialize_field("timestamp", &self.timestamp)?;
        st.serialize_field("totalCpuPercent", &self.total_cpu_percent)?;
        st.serialize_field("totalMemoryMB", &self.total_memory_mb)?;
        st.serialize_field("gpuMemoryMB", &self.gpu_memory_mb)?;
        st.serialize_field("gpuCpuPercent", &self.gpu_cpu_percent)?;
        st.serialize_field("gpuProcessCpuPercent", &self.gpu_cpu_percent)?;
        st.serialize_field("gpuVramMB", &self.gpu_vram_mb)?;
        st.serialize_field("gpuUsagePct", &self.gpu_usage_pct)?;
        if let Some(ref adapter) = self.gpu_adapter_name {
            st.serialize_field("gpuAdapterName", adapter)?;
        }
        st.serialize_field("activeTabCount", &self.active_tab_count)?;
        st.serialize_field("hibernatedTabCount", &self.hibernated_tab_count)?;
        st.serialize_field("estimatedMemorySavedMB", &self.estimated_memory_saved_mb)?;
        st.serialize_field(
            "estimatedRamSavedMb",
            &(self.estimated_memory_saved_mb as f64),
        )?;
        st.serialize_field(
            "estimatedCpuSavedPercent",
            &self.estimated_cpu_saved_percent,
        )?;
        st.serialize_field("ecoMode", &self.eco_mode)?;
        st.serialize_field("processes", &self.processes)?;
        st.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_serializes_uppercase_units_and_accepts_legacy_aliases() {
        let legacy = r#"{
            "timestamp": 123,
            "totalCpuPercent": 12.5,
            "totalMemoryMb": 1024,
            "gpuMemoryMb": 256,
            "gpuCpuPercent": 3.0,
            "activeTabCount": 4,
            "hibernatedTabCount": 1,
            "estimatedMemorySavedMb": 85,
            "estimatedCpuSavedPercent": 1.8,
            "ecoMode": "eco",
            "processes": [
                {
                    "pid": 42,
                    "type": "tab",
                    "name": "Tab",
                    "cpuPercent": 2.0,
                    "memoryKb": 51200
                }
            ]
        }"#;
        let metrics: SystemMetrics = serde_json::from_str(legacy).unwrap();
        assert_eq!(metrics.total_memory_mb, 1024);
        assert_eq!(metrics.gpu_memory_mb, 256);
        assert_eq!(metrics.estimated_memory_saved_mb, 85);
        assert_eq!(metrics.processes[0].memory_kb, 51200);

        let serialized = serde_json::to_string(&metrics).unwrap();
        assert!(serialized.contains("\"totalMemoryMB\":1024"));
        assert!(serialized.contains("\"gpuMemoryMB\":256"));
        assert!(serialized.contains("\"estimatedMemorySavedMB\":85"));
        assert!(serialized.contains("\"memoryKB\":51200"));
        assert!(!serialized.contains("\"totalMemoryMb\""));
        assert!(!serialized.contains("\"memoryKb\""));
    }
}
