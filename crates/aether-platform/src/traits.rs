use crate::types::{
    AppearanceMode, BackdropCapabilities, BackdropMaterial, BiometricOutcome, GpuTelemetry,
    MemoryPressure, NativeWindowHandle, OsInfo, PlatformError, ProcessQosTier, SealerKind,
    SystemMemoryStats, WindowBounds, WindowCornerPolicy, WindowState,
};
use zeroize::Zeroizing;

/// Portable window management contract implemented per desktop OS.
pub trait PlatformWindow: Send + Sync {
    /// Returns the opaque native window handle.
    fn native_handle(&self) -> NativeWindowHandle;

    /// Returns the current physical pixel bounds.
    fn bounds(&self) -> Result<WindowBounds, PlatformError>;

    /// Moves and resizes the window in physical pixels.
    fn set_bounds(&self, bounds: WindowBounds) -> Result<(), PlatformError>;

    /// Returns the current window presentation state.
    fn state(&self) -> Result<WindowState, PlatformError>;

    /// Transitions the window to the requested presentation state.
    fn set_state(&self, state: WindowState) -> Result<(), PlatformError>;

    /// Updates the OS titlebar / accessibility window title.
    fn set_title(&self, title: &str) -> Result<(), PlatformError>;

    /// Sets whether the window floats above normal desktop windows (e.g. PiP / Little Aether).
    fn set_always_on_top(&self, always_on_top: bool) -> Result<(), PlatformError>;

    /// Returns the current DPI scale factor (`1.0` = 96 DPI).
    fn scale_factor(&self) -> Result<f32, PlatformError>;

    /// Returns `true` if the window currently holds OS input focus.
    fn is_focused(&self) -> Result<bool, PlatformError>;

    /// Brings the window to the foreground and requests OS input focus.
    fn focus(&self) -> Result<(), PlatformError>;
}

/// Native compositor backdrop, corner radius, and appearance contract.
pub trait PlatformBackdrop: Send + Sync {
    /// Queries host compositor backdrop capabilities.
    fn capabilities(&self) -> BackdropCapabilities;

    /// Applies a backdrop material to a native window.
    fn apply_backdrop(
        &self,
        window: NativeWindowHandle,
        material: BackdropMaterial,
        appearance: AppearanceMode,
    ) -> Result<(), PlatformError>;

    /// Applies a native corner rounding policy to a native window.
    fn set_corner_policy(
        &self,
        window: NativeWindowHandle,
        policy: WindowCornerPolicy,
    ) -> Result<(), PlatformError>;
}

/// OS secure credential storage and user biometric verification contract.
pub trait PlatformSecureStore: Send + Sync {
    /// Stores a secret under `(service, account)`, overwriting any existing entry.
    fn set_secret(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), PlatformError>;

    /// Retrieves a secret under `(service, account)` wrapped in [`Zeroizing`].
    fn get_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError>;

    /// Deletes a secret if present, returning `true` if an entry existed.
    fn delete_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError>;

    /// Checks whether a secret exists without returning its bytes.
    fn has_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError>;

    /// Returns `true` if platform biometric authentication is enrolled and usable.
    fn is_biometric_available(&self) -> bool;

    /// Prompts the user for OS biometric / local authentication with a localized reason.
    fn authenticate_biometric(&self, reason: &str) -> Result<BiometricOutcome, PlatformError>;
}

/// OS process QoS, CPU throttling, and working-set governor contract.
pub trait PlatformResourceGovernor: Send + Sync {
    /// Assigns an OS scheduling / energy QoS tier to the specified process ID.
    fn set_process_qos(&self, pid: u32, tier: ProcessQosTier) -> Result<(), PlatformError>;

    /// Hints the OS virtual memory manager to trim working-set pages for `pid`.
    fn trim_working_set(&self, pid: u32) -> Result<(), PlatformError>;

    /// Applies a soft or hard resident memory cap in MiB for `pid` (e.g., JobObject / cgroups v2).
    fn apply_memory_limit_mb(&self, pid: u32, limit_mb: u64) -> Result<(), PlatformError>;

    /// Queries the host's current memory pressure classification.
    fn memory_pressure(&self) -> Result<MemoryPressure, PlatformError>;
}

/// Hardware GPU, memory, and OS metadata telemetry contract.
pub trait PlatformTelemetry: Send + Sync {
    /// Returns static/session host operating system metadata.
    fn os_info(&self) -> OsInfo;

    /// Samples current GPU adapter and zero-copy scanout telemetry.
    fn gpu_telemetry(&self) -> Result<GpuTelemetry, PlatformError>;

    /// Samples current system and process memory statistics.
    fn memory_stats(&self) -> Result<SystemMemoryStats, PlatformError>;
}

/// Hardware-backed key/blob sealing contract (TPM-CNG, Secure Enclave, TPM2/SecretService).
pub trait PlatformVaultSealer: Send + Sync {
    /// Identifies the underlying sealing backend.
    fn sealer_kind(&self) -> SealerKind;

    /// Returns `true` when sealing is bound to dedicated hardware security silicon.
    fn is_hardware_backed(&self) -> bool;

    /// Seals `plaintext` bound to domain-separation `context`.
    fn seal(&self, context: &str, plaintext: &[u8]) -> Result<Vec<u8>, PlatformError>;

    /// Unseals a previously sealed blob, verifying `context` binding.
    fn unseal(&self, context: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, PlatformError>;
}
