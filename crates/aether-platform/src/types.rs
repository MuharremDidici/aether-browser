use serde::{Deserialize, Serialize};
use std::fmt;

/// Portable error type returned by platform abstraction implementations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlatformError {
    /// Requested platform feature is unavailable on the host OS or environment.
    Unsupported(String),
    /// Named key or resource was not found.
    NotFound(String),
    /// Caller-supplied parameters or buffer contents were invalid.
    InvalidInput(String),
    /// Hardware or OS security boundary rejected the operation.
    PermissionDenied(String),
    /// Biometric verification failed or was cancelled.
    Biometric(BiometricOutcome),
    /// Cryptographic sealing or unsealing failed.
    SealingFailed(String),
    /// Internal synchronization or OS backend failure.
    Internal(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(msg) => write!(f, "platform feature unsupported: {msg}"),
            Self::NotFound(msg) => write!(f, "platform resource not found: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid platform input: {msg}"),
            Self::PermissionDenied(msg) => write!(f, "platform permission denied: {msg}"),
            Self::Biometric(outcome) => write!(f, "biometric error: {outcome:?}"),
            Self::SealingFailed(msg) => write!(f, "vault sealing failed: {msg}"),
            Self::Internal(msg) => write!(f, "platform internal error: {msg}"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// Desktop operating system family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OsKind {
    /// Microsoft Windows (Win32 / Win11 Mica / DPAPI / TPM-CNG).
    Windows,
    /// Apple macOS (AppKit / Liquid Glass / Keychain / Secure Enclave).
    MacOs,
    /// Linux desktop (Wayland or X11 / SecretService / cgroups v2).
    Linux,
}

/// Host operating system metadata snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsInfo {
    /// Operating system family.
    pub os_kind: OsKind,
    /// Human-readable OS version string (e.g. `"11 24H2"`, `"15.2"`, `"6.11"`).
    pub os_version: String,
    /// Target CPU architecture (e.g. `"x86_64"`, `"aarch64"`).
    pub arch: String,
    /// Whether the active Linux session uses Wayland instead of X11.
    pub is_wayland: bool,
}

/// Opaque, portable native window handle representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NativeWindowHandle {
    /// Win32 `HWND` represented as a signed pointer-sized integer.
    Win32Hwnd(isize),
    /// AppKit `NSWindow*` or `NSView*` pointer address.
    MacOsNsWindow(usize),
    /// Wayland `wl_surface*` pointer address.
    WaylandSurface(usize),
    /// X11 `Window` XID.
    X11Window(u32),
    /// Synthetic headless handle for tests and non-GUI environments.
    Headless(u64),
}

/// Physical pixel rectangle for a platform window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowBounds {
    /// Left coordinate in physical pixels.
    pub x: i32,
    /// Top coordinate in physical pixels.
    pub y: i32,
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
}

/// Lifecycle presentation state of a top-level window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowState {
    /// Normal floating/restored window.
    Normal,
    /// Minimized to taskbar/dock.
    Minimized,
    /// Maximized to desktop work area.
    Maximized,
    /// Borderless fullscreen.
    Fullscreen,
}

/// Native backdrop / compositor translucency material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BackdropMaterial {
    /// Solid opaque surface with no OS compositor material.
    None,
    /// Windows 11 Mica material.
    Mica,
    /// Windows 11 Mica Alt tabbed material.
    MicaAlt,
    /// Windows Acrylic / translucent blur.
    Acrylic,
    /// macOS `NSGlassEffectView` / `NSVisualEffectView` Liquid Glass.
    LiquidGlass,
    /// Linux Wayland `ext_background_effect_v1` compositor backdrop.
    WaylandExtBackground,
    /// Zero-blur tonal surface fallback.
    Tonal,
}

/// Window corner rounding preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowCornerPolicy {
    /// Let the OS compositor decide.
    Default,
    /// Sharp square corners.
    Square,
    /// Standard rounded corners.
    Rounded,
    /// Subtle small-radius corners.
    RoundedSmall,
}

/// System or window appearance theme hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppearanceMode {
    /// Dark chrome appearance.
    Dark,
    /// Light chrome appearance.
    Light,
    /// Follow host desktop theme.
    System,
}

/// Capabilities advertised by the host compositor for backdrop effects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackdropCapabilities {
    /// Target OS kind.
    pub os_kind: OsKind,
    /// Whether native zero-blur or compositor-backed translucency is supported.
    pub supports_translucent_backdrop: bool,
    /// Whether per-window corner rounding APIs are supported.
    pub supports_corner_policy: bool,
    /// Materials supported on the current host session.
    pub supported_materials: Vec<BackdropMaterial>,
    /// Preferred default material for the current desktop environment.
    pub preferred_material: BackdropMaterial,
}

/// Outcome of a platform biometric authentication prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BiometricOutcome {
    /// User verified identity via Windows Hello, Touch ID, or Polkit.
    Verified,
    /// User explicitly dismissed or cancelled the prompt.
    Cancelled,
    /// Biometric hardware or OS enrollment is unavailable.
    Unavailable,
    /// Authentication was attempted and rejected.
    Failed(String),
    /// Too many failed attempts; OS temporarily locked biometric auth.
    LockedOut,
}

/// OS process / tab scheduling and energy-efficiency tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProcessQosTier {
    /// Foreground interactive latency-sensitive workload.
    Interactive,
    /// Standard background or utility workload.
    Normal,
    /// EcoQoS / Efficiency-core / cgroup-throttled background workload.
    Eco,
    /// Frozen / suspended process state.
    Suspended,
}

/// Host memory pressure classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MemoryPressure {
    /// Ample physical RAM available.
    Normal,
    /// Elevated memory utilization; trim caches and suspend idle tabs.
    Moderate,
    /// Critical memory pressure; aggressively hibernate background processes.
    Critical,
}

/// GPU adapter and compositor scanout telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuTelemetry {
    /// Adapter marketing name (e.g. `"NVIDIA GeForce RTX 4070"`, `"Apple M4 Pro"`).
    pub adapter_name: String,
    /// PCI vendor ID when available (e.g. `0x10DE`, `0x8086`, `0x1002`).
    pub vendor_id: u32,
    /// Dedicated/shared video memory currently allocated by the browser in MiB.
    pub vram_used_mb: u64,
    /// Total adapter video memory budget in MiB.
    pub vram_total_mb: u64,
    /// Whether hardware GPU compositing is active.
    pub hardware_accelerated: bool,
    /// Whether zero-copy hardware overlay / MPO independent flip is active.
    pub zero_copy_scanout_active: bool,
    /// Driver version string when reported by the OS.
    pub driver_version: Option<String>,
}

/// Cross-platform system and process memory usage snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemMemoryStats {
    /// Total physical RAM in MiB.
    pub total_ram_mb: u64,
    /// Available physical RAM in MiB.
    pub available_ram_mb: u64,
    /// Browser process group resident set size (RSS / Working Set) in MiB.
    pub process_rss_mb: u64,
    /// Private working set / footprint (`Private WS` / `phys_footprint` / `PSS`) in MiB.
    pub process_private_mb: u64,
}

/// Hardware or OS-backed sealing mechanism used by [`crate::PlatformVaultSealer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SealerKind {
    /// Windows TPM 2.0 via Cryptography Next Generation (CNG).
    TpmCng,
    /// Windows Data Protection API (user-scoped).
    Dpapi,
    /// Apple Secure Enclave + Keychain.
    SecureEnclave,
    /// Linux TPM 2.0 / kernel keyring.
    LinuxTpm2,
    /// Linux `oo7` / Freedesktop SecretService.
    SecretService,
    /// Portable in-memory test sealer (not for production secret persistence).
    InMemoryMock,
}
