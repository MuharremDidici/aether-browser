use crate::traits::{
    PlatformBackdrop, PlatformResourceGovernor, PlatformSecureStore, PlatformTelemetry,
    PlatformVaultSealer, PlatformWindow,
};
use crate::types::{
    AppearanceMode, BackdropCapabilities, BackdropMaterial, BiometricOutcome, GpuTelemetry,
    MemoryPressure, NativeWindowHandle, OsInfo, OsKind, PlatformError, ProcessQosTier, SealerKind,
    SystemMemoryStats, WindowBounds, WindowCornerPolicy, WindowState,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

/// Portable in-memory mock implementation of [`PlatformWindow`].
#[derive(Debug)]
pub struct MockPlatformWindow {
    handle: NativeWindowHandle,
    inner: Mutex<MockWindowInner>,
}

#[derive(Debug, Clone)]
struct MockWindowInner {
    bounds: WindowBounds,
    state: WindowState,
    title: String,
    always_on_top: bool,
    scale_factor: f32,
    focused: bool,
}

impl MockPlatformWindow {
    /// Creates a new headless mock window with deterministic defaults.
    pub fn new(id: u64, bounds: WindowBounds) -> Self {
        Self {
            handle: NativeWindowHandle::Headless(id),
            inner: Mutex::new(MockWindowInner {
                bounds,
                state: WindowState::Normal,
                title: String::from("Aether"),
                always_on_top: false,
                scale_factor: 1.0,
                focused: true,
            }),
        }
    }

    /// Overrides the simulated DPI scale factor.
    pub fn set_mock_scale_factor(&self, scale_factor: f32) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.scale_factor = scale_factor;
    }

    /// Returns the last title assigned via [`PlatformWindow::set_title`].
    pub fn title(&self) -> String {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .title
            .clone()
    }

    /// Returns whether always-on-top is currently enabled.
    pub fn is_always_on_top(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .always_on_top
    }
}

impl PlatformWindow for MockPlatformWindow {
    fn native_handle(&self) -> NativeWindowHandle {
        self.handle
    }

    fn bounds(&self) -> Result<WindowBounds, PlatformError> {
        Ok(self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .bounds)
    }

    fn set_bounds(&self, bounds: WindowBounds) -> Result<(), PlatformError> {
        if bounds.width == 0 || bounds.height == 0 {
            return Err(PlatformError::InvalidInput(
                "window width and height must be positive".to_string(),
            ));
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        guard.bounds = bounds;
        Ok(())
    }

    fn state(&self) -> Result<WindowState, PlatformError> {
        Ok(self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .state)
    }

    fn set_state(&self, state: WindowState) -> Result<(), PlatformError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        guard.state = state;
        if state == WindowState::Minimized {
            guard.focused = false;
        }
        Ok(())
    }

    fn set_title(&self, title: &str) -> Result<(), PlatformError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        guard.title = title.to_string();
        Ok(())
    }

    fn set_always_on_top(&self, always_on_top: bool) -> Result<(), PlatformError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        guard.always_on_top = always_on_top;
        Ok(())
    }

    fn scale_factor(&self) -> Result<f32, PlatformError> {
        Ok(self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .scale_factor)
    }

    fn is_focused(&self) -> Result<bool, PlatformError> {
        Ok(self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .focused)
    }

    fn focus(&self) -> Result<(), PlatformError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        guard.focused = true;
        if guard.state == WindowState::Minimized {
            guard.state = WindowState::Normal;
        }
        Ok(())
    }
}

/// Recorded backdrop assignment for a window in [`MockPlatformBackdrop`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedBackdropRecord {
    /// Material applied.
    pub material: BackdropMaterial,
    /// Appearance mode requested.
    pub appearance: AppearanceMode,
}

/// Portable in-memory mock implementation of [`PlatformBackdrop`].
#[derive(Debug)]
pub struct MockPlatformBackdrop {
    capabilities: BackdropCapabilities,
    applied: Mutex<HashMap<NativeWindowHandle, AppliedBackdropRecord>>,
    corners: Mutex<HashMap<NativeWindowHandle, WindowCornerPolicy>>,
}

impl MockPlatformBackdrop {
    /// Builds a mock backdrop controller preconfigured for the specified OS.
    pub fn for_os(os_kind: OsKind) -> Self {
        let (supported_materials, preferred_material) = match os_kind {
            OsKind::Windows => (
                vec![
                    BackdropMaterial::None,
                    BackdropMaterial::Mica,
                    BackdropMaterial::MicaAlt,
                    BackdropMaterial::Acrylic,
                    BackdropMaterial::Tonal,
                ],
                BackdropMaterial::Mica,
            ),
            OsKind::MacOs => (
                vec![
                    BackdropMaterial::None,
                    BackdropMaterial::LiquidGlass,
                    BackdropMaterial::Tonal,
                ],
                BackdropMaterial::LiquidGlass,
            ),
            OsKind::Linux => (
                vec![
                    BackdropMaterial::None,
                    BackdropMaterial::WaylandExtBackground,
                    BackdropMaterial::Tonal,
                ],
                BackdropMaterial::Tonal,
            ),
        };
        Self {
            capabilities: BackdropCapabilities {
                os_kind,
                supports_translucent_backdrop: true,
                supports_corner_policy: true,
                supported_materials,
                preferred_material,
            },
            applied: Mutex::new(HashMap::new()),
            corners: Mutex::new(HashMap::new()),
        }
    }

    /// Returns the last backdrop record applied to `window`.
    pub fn applied_for(&self, window: NativeWindowHandle) -> Option<AppliedBackdropRecord> {
        self.applied
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&window)
            .cloned()
    }

    /// Returns the last corner policy applied to `window`.
    pub fn corner_policy_for(&self, window: NativeWindowHandle) -> Option<WindowCornerPolicy> {
        self.corners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&window)
            .copied()
    }
}

impl PlatformBackdrop for MockPlatformBackdrop {
    fn capabilities(&self) -> BackdropCapabilities {
        self.capabilities.clone()
    }

    fn apply_backdrop(
        &self,
        window: NativeWindowHandle,
        material: BackdropMaterial,
        appearance: AppearanceMode,
    ) -> Result<(), PlatformError> {
        if !self.capabilities.supported_materials.contains(&material) {
            return Err(PlatformError::Unsupported(format!(
                "{material:?} is not supported on {:?}",
                self.capabilities.os_kind
            )));
        }
        self.applied
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .insert(
                window,
                AppliedBackdropRecord {
                    material,
                    appearance,
                },
            );
        Ok(())
    }

    fn set_corner_policy(
        &self,
        window: NativeWindowHandle,
        policy: WindowCornerPolicy,
    ) -> Result<(), PlatformError> {
        self.corners
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .insert(window, policy);
        Ok(())
    }
}

type SecretMap = HashMap<(String, String), Zeroizing<Vec<u8>>>;

/// Portable in-memory mock implementation of [`PlatformSecureStore`].
#[derive(Debug)]
pub struct MockPlatformSecureStore {
    secrets: Mutex<SecretMap>,
    biometric_available: Mutex<bool>,
    next_biometric_outcome: Mutex<BiometricOutcome>,
}

impl Default for MockPlatformSecureStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MockPlatformSecureStore {
    /// Creates an empty in-memory secure store with biometric verification enabled.
    pub fn new() -> Self {
        Self {
            secrets: Mutex::new(HashMap::new()),
            biometric_available: Mutex::new(true),
            next_biometric_outcome: Mutex::new(BiometricOutcome::Verified),
        }
    }

    /// Configures simulated biometric availability and response outcome.
    pub fn set_biometric_behavior(&self, available: bool, outcome: BiometricOutcome) {
        *self
            .biometric_available
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = available;
        *self
            .next_biometric_outcome
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = outcome;
    }
}

impl PlatformSecureStore for MockPlatformSecureStore {
    fn set_secret(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), PlatformError> {
        if service.trim().is_empty() || account.trim().is_empty() {
            return Err(PlatformError::InvalidInput(
                "service and account must be non-empty".to_string(),
            ));
        }
        self.secrets
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .insert(
                (service.to_string(), account.to_string()),
                Zeroizing::new(secret.to_vec()),
            );
        Ok(())
    }

    fn get_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError> {
        let guard = self
            .secrets
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Ok(guard
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }

    fn delete_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError> {
        Ok(self
            .secrets
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .remove(&(service.to_string(), account.to_string()))
            .is_some())
    }

    fn has_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError> {
        Ok(self
            .secrets
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .contains_key(&(service.to_string(), account.to_string())))
    }

    fn is_biometric_available(&self) -> bool {
        *self
            .biometric_available
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn authenticate_biometric(&self, reason: &str) -> Result<BiometricOutcome, PlatformError> {
        if reason.trim().is_empty() {
            return Err(PlatformError::InvalidInput(
                "biometric prompt reason cannot be empty".to_string(),
            ));
        }
        if !self.is_biometric_available() {
            return Ok(BiometricOutcome::Unavailable);
        }
        Ok(self
            .next_biometric_outcome
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .clone())
    }
}

/// Portable in-memory mock implementation of [`PlatformResourceGovernor`].
#[derive(Debug)]
pub struct MockPlatformResourceGovernor {
    qos_by_pid: Mutex<HashMap<u32, ProcessQosTier>>,
    memory_limits_mb: Mutex<HashMap<u32, u64>>,
    trimmed_pids: Mutex<Vec<u32>>,
    pressure: Mutex<MemoryPressure>,
}

impl Default for MockPlatformResourceGovernor {
    fn default() -> Self {
        Self::new()
    }
}

impl MockPlatformResourceGovernor {
    /// Creates a mock resource governor at [`MemoryPressure::Normal`].
    pub fn new() -> Self {
        Self {
            qos_by_pid: Mutex::new(HashMap::new()),
            memory_limits_mb: Mutex::new(HashMap::new()),
            trimmed_pids: Mutex::new(Vec::new()),
            pressure: Mutex::new(MemoryPressure::Normal),
        }
    }

    /// Sets the simulated system memory pressure level.
    pub fn set_mock_pressure(&self, pressure: MemoryPressure) {
        *self.pressure.lock().unwrap_or_else(|e| e.into_inner()) = pressure;
    }

    /// Returns the recorded QoS tier for `pid`.
    pub fn qos_for(&self, pid: u32) -> Option<ProcessQosTier> {
        self.qos_by_pid
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&pid)
            .copied()
    }

    /// Returns the recorded memory limit in MiB for `pid`.
    pub fn memory_limit_for(&self, pid: u32) -> Option<u64> {
        self.memory_limits_mb
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&pid)
            .copied()
    }

    /// Returns all PIDs that received a working-set trim request.
    pub fn trimmed_pids(&self) -> Vec<u32> {
        self.trimmed_pids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl PlatformResourceGovernor for MockPlatformResourceGovernor {
    fn set_process_qos(&self, pid: u32, tier: ProcessQosTier) -> Result<(), PlatformError> {
        if pid == 0 {
            return Err(PlatformError::InvalidInput(
                "pid 0 cannot be governed".to_string(),
            ));
        }
        self.qos_by_pid
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .insert(pid, tier);
        Ok(())
    }

    fn trim_working_set(&self, pid: u32) -> Result<(), PlatformError> {
        if pid == 0 {
            return Err(PlatformError::InvalidInput(
                "pid 0 cannot be trimmed".to_string(),
            ));
        }
        self.trimmed_pids
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .push(pid);
        Ok(())
    }

    fn apply_memory_limit_mb(&self, pid: u32, limit_mb: u64) -> Result<(), PlatformError> {
        if pid == 0 || limit_mb == 0 {
            return Err(PlatformError::InvalidInput(
                "pid and limit_mb must be positive".to_string(),
            ));
        }
        self.memory_limits_mb
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?
            .insert(pid, limit_mb);
        Ok(())
    }

    fn memory_pressure(&self) -> Result<MemoryPressure, PlatformError> {
        Ok(*self
            .pressure
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?)
    }
}

/// Portable in-memory mock implementation of [`PlatformTelemetry`].
#[derive(Debug, Clone)]
pub struct MockPlatformTelemetry {
    os_info: OsInfo,
    gpu: GpuTelemetry,
    memory: SystemMemoryStats,
}

impl MockPlatformTelemetry {
    /// Constructs telemetry fixtures for a chosen [`OsKind`].
    pub fn for_os(os_kind: OsKind) -> Self {
        let (os_version, arch, is_wayland, adapter_name, vendor_id) = match os_kind {
            OsKind::Windows => ("11 24H2", "x86_64", false, "Mock DX11 Adapter", 0x10DE),
            OsKind::MacOs => ("15.2", "aarch64", false, "Mock Apple Metal GPU", 0x106B),
            OsKind::Linux => ("6.11", "x86_64", true, "Mock Vulkan Adapter", 0x1002),
        };
        Self {
            os_info: OsInfo {
                os_kind,
                os_version: os_version.to_string(),
                arch: arch.to_string(),
                is_wayland,
            },
            gpu: GpuTelemetry {
                adapter_name: adapter_name.to_string(),
                vendor_id,
                vram_used_mb: 128,
                vram_total_mb: 8192,
                hardware_accelerated: true,
                zero_copy_scanout_active: true,
                driver_version: Some("1.0.0-mock".to_string()),
            },
            memory: SystemMemoryStats {
                total_ram_mb: 32768,
                available_ram_mb: 18432,
                process_rss_mb: 112,
                process_private_mb: 84,
            },
        }
    }
}

impl PlatformTelemetry for MockPlatformTelemetry {
    fn os_info(&self) -> OsInfo {
        self.os_info.clone()
    }

    fn gpu_telemetry(&self) -> Result<GpuTelemetry, PlatformError> {
        Ok(self.gpu.clone())
    }

    fn memory_stats(&self) -> Result<SystemMemoryStats, PlatformError> {
        Ok(self.memory.clone())
    }
}

/// Portable in-memory domain-separated mock implementation of [`PlatformVaultSealer`].
///
/// Prefixes sealed bytes with the context length and context tag + XOR keystream so unit tests
/// verify context binding, corruption detection, and roundtrip sealing without OS APIs.
#[derive(Debug, Clone)]
pub struct MockPlatformVaultSealer {
    kind: SealerKind,
    hardware_backed: bool,
    key_material: [u8; 32],
}

impl Default for MockPlatformVaultSealer {
    fn default() -> Self {
        Self::new(SealerKind::InMemoryMock, false)
    }
}

impl MockPlatformVaultSealer {
    /// Creates a deterministic in-memory sealer for tests.
    pub fn new(kind: SealerKind, hardware_backed: bool) -> Self {
        Self {
            kind,
            hardware_backed,
            key_material: [0xA7; 32],
        }
    }

    fn xor_payload(&self, context: &str, data: &[u8]) -> Vec<u8> {
        let ctx = context.as_bytes();
        data.iter()
            .enumerate()
            .map(|(idx, byte)| {
                let k = self.key_material[idx % self.key_material.len()];
                let c = ctx.get(idx % ctx.len().max(1)).copied().unwrap_or(0x5A);
                byte ^ k ^ c
            })
            .collect()
    }
}

impl PlatformVaultSealer for MockPlatformVaultSealer {
    fn sealer_kind(&self) -> SealerKind {
        self.kind
    }

    fn is_hardware_backed(&self) -> bool {
        self.hardware_backed
    }

    fn seal(&self, context: &str, plaintext: &[u8]) -> Result<Vec<u8>, PlatformError> {
        if context.is_empty() {
            return Err(PlatformError::InvalidInput(
                "sealing context cannot be empty".to_string(),
            ));
        }
        let ctx_bytes = context.as_bytes();
        let ctx_len = u32::try_from(ctx_bytes.len())
            .map_err(|_| PlatformError::InvalidInput("context too large".to_string()))?;
        let mut out = Vec::with_capacity(4 + ctx_bytes.len() + plaintext.len());
        out.extend_from_slice(&ctx_len.to_le_bytes());
        out.extend_from_slice(ctx_bytes);
        out.extend_from_slice(&self.xor_payload(context, plaintext));
        Ok(out)
    }

    fn unseal(&self, context: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        if context.is_empty() {
            return Err(PlatformError::InvalidInput(
                "sealing context cannot be empty".to_string(),
            ));
        }
        if sealed.len() < 4 {
            return Err(PlatformError::SealingFailed(
                "sealed blob is truncated".to_string(),
            ));
        }
        let ctx_len = u32::from_le_bytes([sealed[0], sealed[1], sealed[2], sealed[3]]) as usize;
        if sealed.len() < 4 + ctx_len {
            return Err(PlatformError::SealingFailed(
                "sealed header exceeds blob length".to_string(),
            ));
        }
        let stored_ctx = &sealed[4..4 + ctx_len];
        if stored_ctx != context.as_bytes() {
            return Err(PlatformError::SealingFailed(
                "sealing context mismatch".to_string(),
            ));
        }
        let ciphertext = &sealed[4 + ctx_len..];
        Ok(Zeroizing::new(self.xor_payload(context, ciphertext)))
    }
}

/// Convenience bundle wiring all 6 portable platform trait objects for test harnesses.
#[derive(Clone)]
pub struct MockPlatformBundle {
    /// Window controller.
    pub window: Arc<dyn PlatformWindow>,
    /// Backdrop controller.
    pub backdrop: Arc<dyn PlatformBackdrop>,
    /// Secure secret + biometric store.
    pub secure_store: Arc<dyn PlatformSecureStore>,
    /// Resource & memory governor.
    pub governor: Arc<dyn PlatformResourceGovernor>,
    /// GPU/OS/memory telemetry.
    pub telemetry: Arc<dyn PlatformTelemetry>,
    /// Vault key sealer.
    pub sealer: Arc<dyn PlatformVaultSealer>,
}

impl MockPlatformBundle {
    /// Creates a complete trait-object bundle simulating `os_kind`.
    pub fn for_os(os_kind: OsKind) -> Self {
        Self {
            window: Arc::new(MockPlatformWindow::new(
                1,
                WindowBounds {
                    x: 100,
                    y: 100,
                    width: 1440,
                    height: 900,
                },
            )),
            backdrop: Arc::new(MockPlatformBackdrop::for_os(os_kind)),
            secure_store: Arc::new(MockPlatformSecureStore::new()),
            governor: Arc::new(MockPlatformResourceGovernor::new()),
            telemetry: Arc::new(MockPlatformTelemetry::for_os(os_kind)),
            sealer: Arc::new(MockPlatformVaultSealer::default()),
        }
    }
}
