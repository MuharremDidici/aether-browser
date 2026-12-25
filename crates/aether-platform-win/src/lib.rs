//! Windows 11 implementation of `aether-platform` trait contracts.
//!
//! Provides:
//! - [`WinBackdrop`] (`PlatformBackdrop`): Windows 11 build >= 22000 Mica capability & DWM policy
//! - [`WinSecureStore`] (`PlatformSecureStore`): Win32 DPAPI (`CryptProtectData`/`CryptUnprotectData`) + NTFS user-only DACL
//! - [`WinResourceGovernor`] (`PlatformResourceGovernor`): `SetProcessInformation(ProcessPowerThrottling)` EcoQoS, `SetProcessWorkingSetSizeEx`, and Job Object limits
//! - [`WinTelemetry`] (`PlatformTelemetry`): OS locale, `RtlGetVersion`, `PrivateWorkingSetSize`, and DXGI telemetry

pub mod backdrop;
pub mod governor;
pub mod secure_store;
pub mod telemetry;

pub use backdrop::{
    apply_backdrop, apply_corner_style, apply_dark_mode, corner_policy_to_dwm_value,
    derive_win_backdrop_policy, extend_frame_into_client_area, is_windows_11_22h2_or_newer,
    is_windows_11_build_or_newer, query_windows_apps_dark_mode, query_windows_version,
    win_backdrop_capabilities, DwmError, WinBackdrop, WinBackdropPolicy, WINDOWS_11_22H2_MIN_BUILD,
    WINDOWS_11_MIN_BUILD,
};
pub use governor::{classify_win_memory_pressure, WinResourceGovernor};
pub use secure_store::{dpapi_protect, dpapi_unprotect, harden_path_user_only_acl, WinSecureStore};
pub use telemetry::WinTelemetry;

#[cfg(test)]
mod tests {
    use super::*;
    use aether_platform::{
        AppearanceMode, BackdropMaterial, MemoryPressure, NativeWindowHandle, OsKind,
        PlatformBackdrop, PlatformError, PlatformResourceGovernor, PlatformSecureStore,
        PlatformTelemetry, ProcessQosTier, WindowCornerPolicy,
    };

    #[test]
    fn win11_backdrop_capabilities_and_policy_enforce_build_gate() {
        assert!(!is_windows_11_build_or_newer(10, 19045));
        assert!(is_windows_11_build_or_newer(10, 22000));
        assert!(!is_windows_11_22h2_or_newer(10, 22000));
        assert!(is_windows_11_22h2_or_newer(10, 22621));
        assert!(is_windows_11_22h2_or_newer(10, 26100));

        let win11 = WinBackdrop::with_win11_override(true);
        let caps11 = win11.capabilities();
        assert_eq!(caps11.os_kind, OsKind::Windows);
        assert_eq!(caps11.preferred_material, BackdropMaterial::Mica);
        assert!(caps11.supported_materials.contains(&BackdropMaterial::Mica));
        assert!(caps11
            .supported_materials
            .contains(&BackdropMaterial::Acrylic));
        assert!(caps11.supports_corner_policy);

        let policy =
            derive_win_backdrop_policy(true, BackdropMaterial::Mica, AppearanceMode::Dark).unwrap();
        assert_eq!(policy.dwm_backdrop_type, 2);
        assert!(policy.immersive_dark_mode);
        assert!(policy.extend_glass_frame);

        let win10 = WinBackdrop::with_win11_override(false);
        let caps10 = win10.capabilities();
        assert_eq!(caps10.preferred_material, BackdropMaterial::Tonal);
        assert!(!caps10.supported_materials.contains(&BackdropMaterial::Mica));
        assert!(!caps10
            .supported_materials
            .contains(&BackdropMaterial::Acrylic));
        assert!(!caps10.supports_translucent_backdrop);
        assert!(matches!(
            derive_win_backdrop_policy(false, BackdropMaterial::Mica, AppearanceMode::Dark),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            derive_win_backdrop_policy(false, BackdropMaterial::Acrylic, AppearanceMode::Dark),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            win11.apply_backdrop(
                NativeWindowHandle::Headless(1),
                BackdropMaterial::Mica,
                AppearanceMode::Dark
            ),
            Err(PlatformError::Unsupported(_))
        ));
        assert_eq!(corner_policy_to_dwm_value(WindowCornerPolicy::Rounded), 2);
    }

    #[test]
    fn memory_pressure_classification_thresholds() {
        assert_eq!(
            classify_win_memory_pressure(32768, 16384, 50),
            MemoryPressure::Normal
        );
        assert_eq!(
            classify_win_memory_pressure(16384, 2000, 82),
            MemoryPressure::Moderate
        );
        assert_eq!(
            classify_win_memory_pressure(16384, 400, 95),
            MemoryPressure::Critical
        );
    }

    #[cfg(windows)]
    #[test]
    fn win32_dpapi_and_ntfs_acl_secure_store_roundtrip() {
        let dir = std::env::temp_dir().join(format!("aether-win-store-{}", uuid::Uuid::new_v4()));
        let store = WinSecureStore::with_root_dir(&dir);

        store
            .set_secret("aether-vault", "primary", b"super-secret-master-key")
            .unwrap();
        assert!(store.has_secret("aether-vault", "primary").unwrap());

        let loaded = store
            .get_secret("aether-vault", "primary")
            .unwrap()
            .expect("secret must exist");
        assert_eq!(&*loaded, b"super-secret-master-key");

        // Verify DPAPI raw ciphertext on disk does not contain plaintext.
        let raw_files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(raw_files.len(), 1);
        let disk_bytes = std::fs::read(raw_files[0].path()).unwrap();
        assert!(!disk_bytes
            .windows(b"super-secret-master-key".len())
            .any(|w| w == b"super-secret-master-key"));

        // Direct DPAPI entropy binding check.
        let sealed = dpapi_protect(b"payload", b"context-a").unwrap();
        assert!(dpapi_unprotect(&sealed, b"context-b").is_err());
        assert_eq!(
            &*dpapi_unprotect(&sealed, b"context-a").unwrap(),
            b"payload"
        );

        assert!(store.delete_secret("aether-vault", "primary").unwrap());
        assert!(!store.has_secret("aether-vault", "primary").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn win32_resource_governor_eco_qos_trim_and_memory_pressure() {
        let gov = WinResourceGovernor::new();
        let self_pid = std::process::id();

        gov.set_process_qos(self_pid, ProcessQosTier::Eco).unwrap();
        gov.set_process_qos(self_pid, ProcessQosTier::Normal)
            .unwrap();
        gov.trim_working_set(self_pid).unwrap();
        let _pressure = gov.memory_pressure().unwrap();

        assert!(matches!(
            gov.set_process_qos(0, ProcessQosTier::Eco),
            Err(PlatformError::InvalidInput(_))
        ));
    }

    #[cfg(windows)]
    #[test]
    fn win32_telemetry_reports_locale_private_working_set_and_memory() {
        let tel = WinTelemetry::new();
        let info = tel.os_info();
        assert_eq!(info.os_kind, OsKind::Windows);
        assert!(!info.is_wayland);
        assert!(!tel.os_locale().trim().is_empty());

        let pws = tel
            .query_private_working_set_bytes(std::process::id())
            .unwrap();
        assert!(pws > 0);

        let mem = tel.memory_stats().unwrap();
        assert!(mem.total_ram_mb > 0);
        assert!(mem.available_ram_mb <= mem.total_ram_mb);
        assert!(mem.process_private_mb <= mem.process_rss_mb + 1);

        let gpu = tel.gpu_telemetry().unwrap();
        assert!(!gpu.adapter_name.is_empty());
    }
}
