//! Pure-Rust, zero-OS-dependency platform contracts for Aether Browser.
//!
//! All operating-system-specific FFI (`Win32`, `AppKit`, `Wayland`/`X11`, `TPM`, `oo7`) is
//! isolated into separate downstream platform crates that implement these traits.

#[cfg(any(test, feature = "test-utils"))]
pub mod mock;
pub mod traits;
pub mod types;

pub use traits::{
    PlatformBackdrop, PlatformResourceGovernor, PlatformSecureStore, PlatformTelemetry,
    PlatformVaultSealer, PlatformWindow,
};
pub use types::{
    AppearanceMode, BackdropCapabilities, BackdropMaterial, BiometricOutcome, GpuTelemetry,
    MemoryPressure, NativeWindowHandle, OsInfo, OsKind, PlatformError, ProcessQosTier, SealerKind,
    SystemMemoryStats, WindowBounds, WindowCornerPolicy, WindowState,
};

#[cfg(test)]
mod tests {
    use super::mock::*;
    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn traits_are_send_sync_and_object_safe() {
        assert_send_sync::<Box<dyn PlatformWindow>>();
        assert_send_sync::<Box<dyn PlatformBackdrop>>();
        assert_send_sync::<Box<dyn PlatformSecureStore>>();
        assert_send_sync::<Box<dyn PlatformResourceGovernor>>();
        assert_send_sync::<Box<dyn PlatformTelemetry>>();
        assert_send_sync::<Box<dyn PlatformVaultSealer>>();

        let bundle = MockPlatformBundle::for_os(OsKind::Windows);
        assert_eq!(bundle.telemetry.os_info().os_kind, OsKind::Windows);
    }

    #[test]
    fn window_lifecycle_and_validation() {
        let win = MockPlatformWindow::new(
            42,
            WindowBounds {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
        );
        assert_eq!(win.native_handle(), NativeWindowHandle::Headless(42));
        win.set_title("Research Space").unwrap();
        assert_eq!(win.title(), "Research Space");
        win.set_always_on_top(true).unwrap();
        assert!(win.is_always_on_top());
        win.set_mock_scale_factor(1.5);
        assert!((win.scale_factor().unwrap() - 1.5).abs() < f32::EPSILON);

        let err = win
            .set_bounds(WindowBounds {
                x: 0,
                y: 0,
                width: 0,
                height: 600,
            })
            .unwrap_err();
        assert!(matches!(err, PlatformError::InvalidInput(_)));

        win.set_state(WindowState::Minimized).unwrap();
        assert!(!win.is_focused().unwrap());
        win.focus().unwrap();
        assert!(win.is_focused().unwrap());
        assert_eq!(win.state().unwrap(), WindowState::Normal);
    }

    #[test]
    fn backdrop_capabilities_enforce_os_support() {
        let mac = MockPlatformBackdrop::for_os(OsKind::MacOs);
        let caps = mac.capabilities();
        assert_eq!(caps.preferred_material, BackdropMaterial::LiquidGlass);

        let handle = NativeWindowHandle::MacOsNsWindow(0x1234);
        mac.apply_backdrop(handle, BackdropMaterial::LiquidGlass, AppearanceMode::Dark)
            .unwrap();
        mac.set_corner_policy(handle, WindowCornerPolicy::Rounded)
            .unwrap();
        assert_eq!(
            mac.applied_for(handle).unwrap().material,
            BackdropMaterial::LiquidGlass
        );
        assert_eq!(
            mac.corner_policy_for(handle),
            Some(WindowCornerPolicy::Rounded)
        );

        let unsupported = mac.apply_backdrop(handle, BackdropMaterial::Mica, AppearanceMode::Dark);
        assert!(matches!(unsupported, Err(PlatformError::Unsupported(_))));
    }

    #[test]
    fn secure_store_secrets_and_biometrics() {
        let store = MockPlatformSecureStore::new();
        store
            .set_secret("aether-vault", "primary", b"top-secret-key")
            .unwrap();
        assert!(store.has_secret("aether-vault", "primary").unwrap());
        let fetched = store
            .get_secret("aether-vault", "primary")
            .unwrap()
            .expect("secret should exist");
        assert_eq!(&*fetched, b"top-secret-key");
        assert!(store.delete_secret("aether-vault", "primary").unwrap());
        assert!(!store.has_secret("aether-vault", "primary").unwrap());

        assert!(store.is_biometric_available());
        assert_eq!(
            store
                .authenticate_biometric("Unlock Private Space")
                .unwrap(),
            BiometricOutcome::Verified
        );

        store.set_biometric_behavior(false, BiometricOutcome::Cancelled);
        assert_eq!(
            store
                .authenticate_biometric("Unlock Private Space")
                .unwrap(),
            BiometricOutcome::Unavailable
        );
    }

    #[test]
    fn resource_governor_and_telemetry_contracts() {
        let gov = MockPlatformResourceGovernor::new();
        gov.set_process_qos(1234, ProcessQosTier::Eco).unwrap();
        gov.apply_memory_limit_mb(1234, 512).unwrap();
        gov.trim_working_set(1234).unwrap();
        assert_eq!(gov.qos_for(1234), Some(ProcessQosTier::Eco));
        assert_eq!(gov.memory_limit_for(1234), Some(512));
        assert_eq!(gov.trimmed_pids(), vec![1234]);

        gov.set_mock_pressure(MemoryPressure::Critical);
        assert_eq!(gov.memory_pressure().unwrap(), MemoryPressure::Critical);

        let tel = MockPlatformTelemetry::for_os(OsKind::Linux);
        assert!(tel.os_info().is_wayland);
        assert!(tel.gpu_telemetry().unwrap().zero_copy_scanout_active);
        assert!(tel.memory_stats().unwrap().total_ram_mb > 0);
    }

    #[test]
    fn vault_sealer_binds_context_and_roundtrips() {
        let sealer = MockPlatformVaultSealer::new(SealerKind::TpmCng, true);
        assert_eq!(sealer.sealer_kind(), SealerKind::TpmCng);
        assert!(sealer.is_hardware_backed());

        let sealed = sealer.seal("aether-vault:v4", b"master-key-bytes").unwrap();
        let unsealed = sealer.unseal("aether-vault:v4", &sealed).unwrap();
        assert_eq!(&*unsealed, b"master-key-bytes");

        let wrong_ctx = sealer.unseal("aether-vault:other", &sealed);
        assert!(matches!(wrong_ctx, Err(PlatformError::SealingFailed(_))));
    }

    #[test]
    fn dto_json_roundtrip() {
        let caps = BackdropCapabilities {
            os_kind: OsKind::Windows,
            supports_translucent_backdrop: true,
            supports_corner_policy: true,
            supported_materials: vec![BackdropMaterial::Mica, BackdropMaterial::Tonal],
            preferred_material: BackdropMaterial::Mica,
        };
        let encoded = serde_json::to_string(&caps).unwrap();
        let decoded: BackdropCapabilities = serde_json::from_str(&encoded).unwrap();
        assert_eq!(caps, decoded);
    }
}
