//! Linux implementation of `aether-platform` trait contracts with 100% portable parsers.
//!
//! All parsers, builders, and contracts compile and pass tests identically on both Windows and Linux:
//! - [`LinuxBackdrop`] (`PlatformBackdrop`): Wayland `ext_background_effect_v1` / KDE blur / X11 fallback
//! - [`LinuxSecureStore`] (`PlatformSecureStore`): `0o700`/`0o600` POSIX permission planner + SecretService/`oo7` contract
//! - [`LinuxResourceGovernor`] (`PlatformResourceGovernor`): `systemd-run --user --scope` builder + `/proc/pressure/memory` PSI parser
//! - [`LinuxTelemetry`] (`PlatformTelemetry`): `/proc/<pid>/smaps_rollup` (`Pss` + `Private_Dirty`) and DRM `fdinfo` GPU busy/VRAM parser

pub mod backdrop;
pub mod governor;
pub mod secure_store;
pub mod telemetry;

pub use backdrop::{
    detect_linux_display_from_env, LinuxBackdrop, LinuxBackdropPlan, LinuxCompositorKind,
    LinuxDisplaySession,
};
pub use governor::{
    build_systemd_scope_args, classify_psi_memory_pressure, parse_proc_pressure_memory,
    qos_to_systemd_cpu_policy, LinuxResourceGovernor, MemoryPsi, PsiMetric, SystemdScopeSpec,
};
pub use secure_store::{
    InMemorySecretServiceBackend, LinuxSecureStore, PosixPermissionPlan, SecretServiceBackend,
    UnsupportedSecretServiceBackend, POSIX_PRIVATE_DIR_MODE, POSIX_PRIVATE_FILE_MODE,
};
pub use telemetry::{
    compute_drm_gpu_busy_percent, parse_drm_fdinfo, parse_os_release_version, parse_proc_meminfo,
    parse_smaps_rollup, vendor_id_for_drm_driver, DrmFdinfo, LinuxTelemetry, SmapsRollup,
};

#[cfg(test)]
mod tests {
    use super::*;
    use aether_platform::{
        AppearanceMode, BackdropMaterial, MemoryPressure, NativeWindowHandle, OsKind,
        PlatformBackdrop, PlatformError, PlatformResourceGovernor, PlatformSecureStore,
        PlatformTelemetry, ProcessQosTier, WindowCornerPolicy,
    };
    use std::sync::Arc;

    #[test]
    fn wayland_kde_and_x11_backdrop_negotiation_and_fallback() {
        assert_eq!(
            detect_linux_display_from_env(Some("wayland"), Some("wayland-0"), None, Some("KDE")),
            (LinuxDisplaySession::Wayland, LinuxCompositorKind::KdeKwin)
        );
        assert_eq!(
            detect_linux_display_from_env(Some("x11"), None, Some(":0"), Some("XFCE")),
            (LinuxDisplaySession::X11, LinuxCompositorKind::Generic)
        );

        let wayland_kde = LinuxBackdrop::with_session(
            LinuxDisplaySession::Wayland,
            LinuxCompositorKind::KdeKwin,
            true,
        );
        let caps = wayland_kde.capabilities();
        assert_eq!(caps.os_kind, OsKind::Linux);
        assert_eq!(
            caps.preferred_material,
            BackdropMaterial::WaylandExtBackground
        );
        let handle = NativeWindowHandle::WaylandSurface(0xCAFE);
        assert_eq!(
            wayland_kde
                .plan_backdrop(BackdropMaterial::WaylandExtBackground, AppearanceMode::Dark)
                .unwrap(),
            LinuxBackdropPlan::WaylandExtBackgroundEffectV1 {
                appearance: AppearanceMode::Dark,
                blur_enabled: true,
            }
        );
        assert!(matches!(
            wayland_kde.apply_backdrop(
                handle,
                BackdropMaterial::WaylandExtBackground,
                AppearanceMode::Dark,
            ),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            wayland_kde.set_corner_policy(handle, WindowCornerPolicy::Rounded),
            Err(PlatformError::Unsupported(_))
        ));
        assert_eq!(wayland_kde.applied_plan_for(handle), None);
        assert_eq!(wayland_kde.corner_policy_for(handle), None);

        // X11 session degrades WaylandExtBackground cleanly to zero-blur TonalFallback in planner.
        let x11 = LinuxBackdrop::with_session(
            LinuxDisplaySession::X11,
            LinuxCompositorKind::Generic,
            false,
        );
        let x11_handle = NativeWindowHandle::X11Window(0x42);
        assert_eq!(
            x11.plan_backdrop(
                BackdropMaterial::WaylandExtBackground,
                AppearanceMode::Light
            )
            .unwrap(),
            LinuxBackdropPlan::TonalFallback {
                appearance: AppearanceMode::Light,
            }
        );
        assert!(matches!(
            x11.apply_backdrop(x11_handle, BackdropMaterial::Mica, AppearanceMode::Dark),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            x11.apply_backdrop(
                NativeWindowHandle::X11Window(0),
                BackdropMaterial::Tonal,
                AppearanceMode::Dark,
            ),
            Err(PlatformError::InvalidInput(_))
        ));
    }

    #[test]
    fn posix_permission_planner_and_secret_service_adapter_contract() {
        let dir = std::env::temp_dir().join(format!("aether-linux-store-{}", uuid::Uuid::new_v4()));
        let backend = Arc::new(InMemorySecretServiceBackend::new());
        let store =
            LinuxSecureStore::new(Arc::clone(&backend) as Arc<dyn SecretServiceBackend>, &dir);
        assert_eq!(store.backend_name(), "in-memory-oo7-secret-service");

        let [dir_plan, file_plan] = store.plan_entry_permissions("aether-vault", "main");
        assert_eq!(dir_plan.mode, 0o700);
        assert_eq!(file_plan.mode, 0o600);
        assert!(dir_plan.validate_observed_mode(0o700).is_ok());
        assert!(file_plan.validate_observed_mode(0o600).is_ok());
        assert!(matches!(
            file_plan.validate_observed_mode(0o644),
            Err(PlatformError::PermissionDenied(_))
        ));
        assert!(matches!(
            dir_plan.validate_observed_mode(0o755),
            Err(PlatformError::PermissionDenied(_))
        ));

        #[cfg(unix)]
        {
            store
                .set_secret("aether-vault", "main", b"linux-oo7-secret")
                .unwrap();
            assert!(store.has_secret("aether-vault", "main").unwrap());
            assert_eq!(
                &*store.get_secret("aether-vault", "main").unwrap().unwrap(),
                b"linux-oo7-secret"
            );
            assert!(store.delete_secret("aether-vault", "main").unwrap());
            assert!(!store.has_secret("aether-vault", "main").unwrap());
        }
        #[cfg(not(unix))]
        {
            // Non-Unix hosts must fail closed rather than silently succeeding without POSIX modes.
            assert!(matches!(
                store.set_secret("aether-vault", "main", b"linux-oo7-secret"),
                Err(PlatformError::Unsupported(_))
            ));
            backend
                .store_secret("aether-vault", "main", b"linux-oo7-secret")
                .unwrap();
            assert!(store.has_secret("aether-vault", "main").unwrap());
            assert_eq!(
                &*store.get_secret("aether-vault", "main").unwrap().unwrap(),
                b"linux-oo7-secret"
            );
            assert!(store.delete_secret("aether-vault", "main").unwrap());
            assert!(!store.has_secret("aether-vault", "main").unwrap());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_linux_secure_store_fails_closed_without_real_backend() {
        let store = LinuxSecureStore::default();
        assert!(matches!(
            store.set_secret("aether-vault", "main", b"secret"),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            store.get_secret("aether-vault", "main"),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            store.delete_secret("aether-vault", "main"),
            Err(PlatformError::Unsupported(_))
        ));
    }

    #[test]
    fn systemd_scope_builder_and_proc_pressure_memory_psi_parser() {
        let gov = LinuxResourceGovernor::new();
        assert!(matches!(
            gov.set_process_qos(4242, ProcessQosTier::Eco),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            gov.trim_working_set(4242),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            gov.apply_memory_limit_mb(4242, 512),
            Err(PlatformError::Unsupported(_))
        ));
        gov.record_planned_qos(4242, ProcessQosTier::Eco).unwrap();
        gov.record_planned_memory_limit_mb(4242, 512).unwrap();

        let args = gov
            .planned_systemd_scope_args(4242, vec!["aether-renderer".into(), "--type=tab".into()])
            .unwrap();
        assert_eq!(
            args,
            vec![
                "--user",
                "--scope",
                "--unit",
                "aether-tab-4242.scope",
                "--slice",
                "app-aether.slice",
                "-p",
                "CPUQuota=50%",
                "-p",
                "CPUWeight=25",
                "-p",
                "MemoryHigh=512M",
                "-p",
                "MemoryMax=640M",
                "--",
                "aether-renderer",
                "--type=tab",
            ]
        );

        let psi_normal = "\
some avg10=0.12 avg60=0.45 avg300=0.30 total=123456
full avg10=0.00 avg60=0.02 avg300=0.01 total=900
";
        gov.set_psi_sample_for_test(psi_normal);
        assert_eq!(gov.memory_pressure().unwrap(), MemoryPressure::Normal);

        let psi_moderate = "\
some avg10=8.40 avg60=3.10 avg300=1.20 total=999999
full avg10=0.80 avg60=0.25 avg300=0.10 total=45000
";
        gov.set_psi_sample_for_test(psi_moderate);
        assert_eq!(gov.memory_pressure().unwrap(), MemoryPressure::Moderate);

        let psi_critical = "\
some avg10=32.50 avg60=18.00 avg300=7.50 total=8888888
full avg10=6.75 avg60=3.10 avg300=1.25 total=2222222
";
        gov.set_psi_sample_for_test(psi_critical);
        assert_eq!(gov.memory_pressure().unwrap(), MemoryPressure::Critical);

        assert!(parse_proc_pressure_memory("invalid line").is_err());
        assert!(parse_proc_pressure_memory("some avg10=NaN avg60=0 avg300=0 total=0").is_err());

        // Large memory limits must saturate cleanly without multiplying overflow before dividing.
        gov.record_planned_memory_limit_mb(9999, u64::MAX / 2)
            .unwrap();
        let huge_args = gov
            .planned_systemd_scope_args(9999, vec!["aether-renderer".into()])
            .unwrap();
        assert!(huge_args
            .iter()
            .any(|a| a == &format!("MemoryHigh={}M", u64::MAX / 2)));
        assert!(huge_args.iter().any(|a| a
            == &format!(
                "MemoryMax={}M",
                (u64::MAX / 2).saturating_add((u64::MAX / 2) / 4)
            )));
    }

    #[test]
    fn smaps_rollup_pss_private_dirty_meminfo_and_drm_fdinfo_parsers() {
        let smaps_sample = "\
55b3c4d00000-7ffd12340000 ---p 00000000 00:00 0                          [rollup]
Rss:              245760 kB
Pss:              131072 kB
Pss_Anon:          98304 kB
Pss_File:          30720 kB
Pss_Shmem:          2048 kB
Shared_Clean:     102400 kB
Shared_Dirty:      12288 kB
Private_Clean:     28672 kB
Private_Dirty:     98304 kB
Swap:               4096 kB
SwapPss:            2048 kB
";
        let rollup = parse_smaps_rollup(smaps_sample).unwrap();
        assert_eq!(rollup.rss_kb, 245760);
        assert_eq!(rollup.pss_kb, 131072);
        assert_eq!(rollup.private_dirty_kb, 98304);
        assert_eq!(rollup.pss_anon_kb, 98304);
        assert_eq!(rollup.swap_pss_kb, 2048);
        assert!(parse_smaps_rollup("nothing useful here").is_err());

        let meminfo_sample = "\
MemTotal:       32768000 kB
MemFree:         4096000 kB
MemAvailable:   18432000 kB
Buffers:          512000 kB
Cached:          8192000 kB
";
        assert_eq!(parse_proc_meminfo(meminfo_sample).unwrap(), (32000, 18000));

        // Realistic amdgpu + i915 DRM fdinfo samples
        let amd_t0 = "\
pos:\t0
flags:\t02100002
mnt_id:\t26
ino:\t890
drm-driver:\tamdgpu
drm-client-id:\t47
drm-pdev:\t0000:03:00.0
drm-memory-vram:\t131072 KiB
drm-memory-gtt:\t32768 KiB
drm-engine-gfx:\t100000000 ns
drm-engine-compute:\t5000000 ns
drm-engine-dec:\t0 ns
";
        let amd_t1 = "\
drm-driver:\tamdgpu
drm-client-id:\t47
drm-pdev:\t0000:03:00.0
drm-resident-vram:\t192 MiB
drm-memory-gtt:\t32 MiB
drm-engine-gfx:\t350000000 ns
drm-engine-compute:\t5000000 ns
";
        let f0 = parse_drm_fdinfo(amd_t0).unwrap();
        let f1 = parse_drm_fdinfo(amd_t1).unwrap();
        assert_eq!(f0.driver.as_deref(), Some("amdgpu"));
        assert_eq!(f0.client_id, Some(47));
        assert_eq!(f0.vram_bytes, 131072 * 1024);
        assert_eq!(f1.vram_bytes, 192 * 1024 * 1024);
        assert_eq!(vendor_id_for_drm_driver("amdgpu"), 0x1002);
        assert_eq!(vendor_id_for_drm_driver("i915"), 0x8086);

        // 250ms gfx busy over 1000ms wall-clock = 25.0%
        let busy = compute_drm_gpu_busy_percent(&f0, &f1, 1_000_000_000);
        assert!((busy - 25.0).abs() < 0.01);
        assert_eq!(compute_drm_gpu_busy_percent(&f0, &f1, 0), 0.0);

        let os_rel = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\n";
        assert_eq!(
            parse_os_release_version(os_rel).as_deref(),
            Some("Arch Linux")
        );

        let tel = LinuxTelemetry::new();
        assert_eq!(tel.os_info().os_kind, OsKind::Linux);
    }
}
