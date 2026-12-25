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
#[derive(Debug, Clone, Default)]
pub struct SystemMetrics {
    pub timestamp: u64,
    pub total_cpu_percent: f32,
    pub total_memory_mb: u64,
    pub gpu_memory_mb: u64,
    /// Chromium GPU-process CPU usage percentage (not DXGI shader occupancy).
    pub gpu_cpu_percent: f32,
    /// Real DXGI per-process dedicated VRAM usage in MB.
    pub gpu_vram_mb: f64,
    /// Real PDH GPU 3D/Video/Compute engine utilization % for tracked browser PIDs.
    pub gpu_usage_pct: f32,
    /// Primary DXGI hardware adapter description when available.
    pub gpu_adapter_name: Option<String>,
    pub active_tab_count: usize,
    pub hibernated_tab_count: usize,
    pub estimated_memory_saved_mb: u64,
    pub estimated_cpu_saved_percent: f32,
    pub eco_mode: EcoMode,
    pub processes: Vec<ProcessMetric>,
}

impl<'de> Deserialize<'de> for SystemMetrics {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SystemMetricsVisitor;

        impl<'de> serde::de::Visitor<'de> for SystemMetricsVisitor {
            type Value = SystemMetrics;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a SystemMetrics JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut timestamp: Option<u64> = None;
                let mut total_cpu_percent: Option<f32> = None;
                let mut total_memory_mb_canon: Option<u64> = None;
                let mut total_memory_mb_alias: Option<u64> = None;
                let mut gpu_memory_mb_canon: Option<u64> = None;
                let mut gpu_memory_mb_alias: Option<u64> = None;
                let mut gpu_cpu_canon: Option<f32> = None;
                let mut gpu_cpu_alias: Option<f32> = None;
                let mut gpu_vram_canon: Option<f64> = None;
                let mut gpu_vram_alias: Option<f64> = None;
                let mut gpu_usage_pct: Option<f32> = None;
                let mut gpu_adapter_name: Option<String> = None;
                let mut active_tab_count: Option<usize> = None;
                let mut hibernated_tab_count: Option<usize> = None;
                let mut mem_saved_canon: Option<u64> = None;
                let mut mem_saved_alias: Option<f64> = None;
                let mut estimated_cpu_saved_percent: Option<f32> = None;
                let mut eco_mode: Option<EcoMode> = None;
                let mut processes: Option<Vec<ProcessMetric>> = None;

                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "timestamp" => timestamp = Some(map.next_value()?),
                        "totalCpuPercent" => total_cpu_percent = Some(map.next_value()?),
                        "totalMemoryMB" => total_memory_mb_canon = Some(map.next_value()?),
                        "totalMemoryMb" => total_memory_mb_alias = Some(map.next_value()?),
                        "gpuMemoryMB" => gpu_memory_mb_canon = Some(map.next_value()?),
                        "gpuMemoryMb" => gpu_memory_mb_alias = Some(map.next_value()?),
                        "gpuCpuPercent" => gpu_cpu_canon = Some(map.next_value()?),
                        "gpuProcessCpuPercent" => gpu_cpu_alias = Some(map.next_value()?),
                        "gpuVramMB" => gpu_vram_canon = Some(map.next_value()?),
                        "gpuVramMb" => gpu_vram_alias = Some(map.next_value()?),
                        "gpuUsagePct" => gpu_usage_pct = Some(map.next_value()?),
                        "gpuAdapterName" => gpu_adapter_name = map.next_value()?,
                        "activeTabCount" => active_tab_count = Some(map.next_value()?),
                        "hibernatedTabCount" => hibernated_tab_count = Some(map.next_value()?),
                        "estimatedMemorySavedMB" => mem_saved_canon = Some(map.next_value()?),
                        "estimatedMemorySavedMb" | "estimatedRamSavedMb" | "ramSavedMb" => {
                            let val: f64 = map.next_value()?;
                            if mem_saved_alias.is_none() || key == "estimatedRamSavedMb" {
                                mem_saved_alias = Some(val);
                            }
                        }
                        "estimatedCpuSavedPercent" => {
                            estimated_cpu_saved_percent = Some(map.next_value()?)
                        }
                        "ecoMode" => eco_mode = Some(map.next_value()?),
                        "processes" => processes = Some(map.next_value()?),
                        _ => {
                            let _ = map.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }

                let estimated_memory_saved_mb = match mem_saved_canon {
                    Some(v) => v,
                    None => match mem_saved_alias {
                        Some(f) if f.is_finite() && f >= 0.0 => f.round() as u64,
                        Some(_) => {
                            return Err(serde::de::Error::custom(
                                "invalid estimatedMemorySavedMB alias value",
                            ));
                        }
                        None => {
                            return Err(serde::de::Error::missing_field("estimatedMemorySavedMB"));
                        }
                    },
                };

                Ok(SystemMetrics {
                    timestamp: timestamp
                        .ok_or_else(|| serde::de::Error::missing_field("timestamp"))?,
                    total_cpu_percent: total_cpu_percent
                        .ok_or_else(|| serde::de::Error::missing_field("totalCpuPercent"))?,
                    total_memory_mb: total_memory_mb_canon
                        .or(total_memory_mb_alias)
                        .ok_or_else(|| serde::de::Error::missing_field("totalMemoryMB"))?,
                    gpu_memory_mb: gpu_memory_mb_canon
                        .or(gpu_memory_mb_alias)
                        .ok_or_else(|| serde::de::Error::missing_field("gpuMemoryMB"))?,
                    gpu_cpu_percent: gpu_cpu_canon
                        .or(gpu_cpu_alias)
                        .ok_or_else(|| serde::de::Error::missing_field("gpuCpuPercent"))?,
                    gpu_vram_mb: gpu_vram_canon.or(gpu_vram_alias).unwrap_or(0.0),
                    gpu_usage_pct: gpu_usage_pct.unwrap_or(0.0),
                    gpu_adapter_name,
                    active_tab_count: active_tab_count
                        .ok_or_else(|| serde::de::Error::missing_field("activeTabCount"))?,
                    hibernated_tab_count: hibernated_tab_count
                        .ok_or_else(|| serde::de::Error::missing_field("hibernatedTabCount"))?,
                    estimated_memory_saved_mb,
                    estimated_cpu_saved_percent: estimated_cpu_saved_percent.ok_or_else(|| {
                        serde::de::Error::missing_field("estimatedCpuSavedPercent")
                    })?,
                    eco_mode: eco_mode.ok_or_else(|| serde::de::Error::missing_field("ecoMode"))?,
                    processes: processes
                        .ok_or_else(|| serde::de::Error::missing_field("processes"))?,
                })
            }
        }

        deserializer.deserialize_map(SystemMetricsVisitor)
    }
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

    #[test]
    fn telemetry_round_trips_dual_emitted_canonical_and_alias_fields() {
        let original = SystemMetrics {
            timestamp: 999,
            total_cpu_percent: 18.4,
            total_memory_mb: 2048,
            gpu_memory_mb: 512,
            gpu_cpu_percent: 4.2,
            gpu_vram_mb: 384.5,
            gpu_usage_pct: 12.7,
            gpu_adapter_name: Some("Test GPU".into()),
            active_tab_count: 6,
            hibernated_tab_count: 2,
            estimated_memory_saved_mb: 170,
            estimated_cpu_saved_percent: 3.5,
            eco_mode: EcoMode::UltraEco,
            processes: vec![ProcessMetric {
                pid: 7,
                proc_type: "Browser".into(),
                name: "aether".into(),
                cpu_percent: 1.5,
                memory_kb: 90000,
                tab_id: None,
                tab_title: None,
            }],
        };

        let json = serde_json::to_string(&original).unwrap();
        assert!(json.contains("\"gpuCpuPercent\":4.2"));
        assert!(json.contains("\"gpuProcessCpuPercent\":4.2"));
        assert!(json.contains("\"estimatedMemorySavedMB\":170"));
        assert!(json.contains("\"estimatedRamSavedMb\":170.0"));

        let decoded: SystemMetrics = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.timestamp, original.timestamp);
        assert_eq!(decoded.total_memory_mb, original.total_memory_mb);
        assert_eq!(decoded.gpu_memory_mb, original.gpu_memory_mb);
        assert_eq!(decoded.gpu_cpu_percent, original.gpu_cpu_percent);
        assert_eq!(decoded.gpu_vram_mb, original.gpu_vram_mb);
        assert_eq!(decoded.gpu_usage_pct, original.gpu_usage_pct);
        assert_eq!(decoded.gpu_adapter_name, original.gpu_adapter_name);
        assert_eq!(
            decoded.estimated_memory_saved_mb,
            original.estimated_memory_saved_mb
        );
        assert_eq!(decoded.eco_mode, original.eco_mode);
        assert_eq!(decoded.processes.len(), 1);
    }
}
