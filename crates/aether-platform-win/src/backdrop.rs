use aether_platform::{
    AppearanceMode, BackdropCapabilities, BackdropMaterial, NativeWindowHandle, OsKind,
    PlatformBackdrop, PlatformError, WindowCornerPolicy,
};

/// Minimum Windows 11 OS build number (`22000`) supporting `DWMWA_SYSTEMBACKDROP_TYPE` Mica.
pub const WINDOWS_11_MIN_BUILD: u32 = 22_000;

/// Returns `true` when `(major, build)` corresponds to Windows 11 or newer.
#[inline]
pub const fn is_windows_11_build_or_newer(major_version: u32, build_number: u32) -> bool {
    major_version > 10 || (major_version == 10 && build_number >= WINDOWS_11_MIN_BUILD)
}

/// Resolved Win32 DWM attributes derived from `(material, appearance, is_win11)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinBackdropPolicy {
    /// `DWMWA_SYSTEMBACKDROP_TYPE` (`DWMSBT_*`) value.
    pub dwm_backdrop_type: i32,
    /// `DWMWA_USE_IMMERSIVE_DARK_MODE` flag.
    pub immersive_dark_mode: bool,
    /// Whether `DwmExtendFrameIntoClientArea(..., -1)` is needed for translucency.
    pub extend_glass_frame: bool,
}

/// Maps a [`WindowCornerPolicy`] to Win32 `DWM_WINDOW_CORNER_PREFERENCE` (`DWMWCP_*`).
#[inline]
pub const fn corner_policy_to_dwm_value(policy: WindowCornerPolicy) -> i32 {
    match policy {
        WindowCornerPolicy::Default => 0,
        WindowCornerPolicy::Square => 1,
        WindowCornerPolicy::Rounded => 2,
        WindowCornerPolicy::RoundedSmall => 3,
    }
}

/// Derives Win32 DWM backdrop policy and validates material support against `is_win11`.
pub fn derive_win_backdrop_policy(
    is_win11: bool,
    material: BackdropMaterial,
    appearance: AppearanceMode,
) -> Result<WinBackdropPolicy, PlatformError> {
    let dwm_backdrop_type = match material {
        BackdropMaterial::None | BackdropMaterial::Tonal => 1,
        BackdropMaterial::Mica if is_win11 => 2,
        BackdropMaterial::MicaAlt if is_win11 => 4,
        BackdropMaterial::Mica | BackdropMaterial::MicaAlt => {
            return Err(PlatformError::Unsupported(
                "Mica/MicaAlt require Windows 11 build >= 22000".to_string(),
            ));
        }
        BackdropMaterial::Acrylic => 3,
        BackdropMaterial::LiquidGlass | BackdropMaterial::WaylandExtBackground => {
            return Err(PlatformError::Unsupported(format!(
                "{material:?} is not supported on Windows"
            )));
        }
    };

    let immersive_dark_mode = matches!(appearance, AppearanceMode::Dark | AppearanceMode::System);
    let extend_glass_frame = matches!(
        material,
        BackdropMaterial::Mica | BackdropMaterial::MicaAlt | BackdropMaterial::Acrylic
    );

    Ok(WinBackdropPolicy {
        dwm_backdrop_type,
        immersive_dark_mode,
        extend_glass_frame,
    })
}

/// Queries the live Windows `(major, minor, build)` version via `RtlGetVersion`.
pub fn query_windows_version() -> (u32, u32, u32) {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct OsVersionInfoW {
            dw_os_version_info_size: u32,
            dw_major_version: u32,
            dw_minor_version: u32,
            dw_build_number: u32,
            dw_platform_id: u32,
            sz_csd_version: [u16; 128],
        }
        #[link(name = "ntdll")]
        extern "system" {
            fn RtlGetVersion(lp_version_information: *mut OsVersionInfoW) -> i32;
        }
        let mut info = OsVersionInfoW {
            dw_os_version_info_size: std::mem::size_of::<OsVersionInfoW>() as u32,
            dw_major_version: 0,
            dw_minor_version: 0,
            dw_build_number: 0,
            dw_platform_id: 0,
            sz_csd_version: [0u16; 128],
        };
        // SAFETY: `info` has `dw_os_version_info_size` initialized to its exact struct size.
        let status = unsafe { RtlGetVersion(&mut info) };
        if status == 0 {
            return (
                info.dw_major_version,
                info.dw_minor_version,
                info.dw_build_number,
            );
        }
        (10, 0, 0)
    }
    #[cfg(not(windows))]
    {
        (0, 0, 0)
    }
}

/// Builds [`BackdropCapabilities`] for a Windows host with `is_win11` support flag.
pub fn win_backdrop_capabilities(is_win11: bool) -> BackdropCapabilities {
    let mut supported_materials = vec![BackdropMaterial::None, BackdropMaterial::Tonal];
    if is_win11 {
        supported_materials.extend([
            BackdropMaterial::Mica,
            BackdropMaterial::MicaAlt,
            BackdropMaterial::Acrylic,
        ]);
    } else {
        supported_materials.push(BackdropMaterial::Acrylic);
    }

    BackdropCapabilities {
        os_kind: OsKind::Windows,
        supports_translucent_backdrop: true,
        supports_corner_policy: is_win11,
        supported_materials,
        preferred_material: if is_win11 {
            BackdropMaterial::Mica
        } else {
            BackdropMaterial::Tonal
        },
    }
}

/// Windows 11 DWM compositor [`PlatformBackdrop`] implementation.
#[derive(Debug, Clone)]
pub struct WinBackdrop {
    is_win11: bool,
}

impl Default for WinBackdrop {
    fn default() -> Self {
        Self::new()
    }
}

impl WinBackdrop {
    /// Detects host Windows 11 capability via `RtlGetVersion`.
    pub fn new() -> Self {
        let (major, _, build) = query_windows_version();
        Self {
            is_win11: is_windows_11_build_or_newer(major, build),
        }
    }

    /// Creates a [`WinBackdrop`] with an explicit Windows 11 capability override (useful for tests).
    pub fn with_win11_override(is_win11: bool) -> Self {
        Self { is_win11 }
    }

    /// Returns `true` when Windows 11 Mica backdrop is supported.
    pub fn is_win11(&self) -> bool {
        self.is_win11
    }
}

impl PlatformBackdrop for WinBackdrop {
    fn capabilities(&self) -> BackdropCapabilities {
        win_backdrop_capabilities(self.is_win11)
    }

    fn apply_backdrop(
        &self,
        window: NativeWindowHandle,
        material: BackdropMaterial,
        appearance: AppearanceMode,
    ) -> Result<(), PlatformError> {
        let policy = derive_win_backdrop_policy(self.is_win11, material, appearance)?;
        let raw_hwnd = match window {
            NativeWindowHandle::Win32Hwnd(hwnd) => hwnd,
            other => {
                return Err(PlatformError::Unsupported(format!(
                    "expected Win32Hwnd, got {other:?}"
                )));
            }
        };
        win_dwm::apply_backdrop(raw_hwnd, policy)
    }

    fn set_corner_policy(
        &self,
        window: NativeWindowHandle,
        policy: WindowCornerPolicy,
    ) -> Result<(), PlatformError> {
        let raw_hwnd = match window {
            NativeWindowHandle::Win32Hwnd(hwnd) => hwnd,
            other => {
                return Err(PlatformError::Unsupported(format!(
                    "expected Win32Hwnd, got {other:?}"
                )));
            }
        };
        win_dwm::apply_corner_policy(raw_hwnd, corner_policy_to_dwm_value(policy))
    }
}

/// Applies `DWMWA_USE_IMMERSIVE_DARK_MODE`, `DWMWA_WINDOW_CORNER_PREFERENCE`, and optional
/// `DWMWA_SYSTEMBACKDROP_TYPE` directly to a live Win32 `HWND`, ignoring per-attribute errors
/// so Windows 10 hosts gracefully skip unsupported Win11 attributes.
pub fn apply_dwm_theme_attrs_best_effort(
    raw_hwnd: isize,
    use_dark_mode: bool,
    corner_preference: i32,
    backdrop_type: Option<i32>,
) {
    win_dwm::apply_theme_attrs_best_effort(
        raw_hwnd,
        use_dark_mode,
        corner_preference,
        backdrop_type,
    );
}

/// Applies `DWMWA_WINDOW_CORNER_PREFERENCE` to a live Win32 `HWND`, ignoring unsupported errors.
pub fn apply_corner_preference_best_effort(raw_hwnd: isize, corner_preference: i32) {
    let _ = win_dwm::apply_corner_policy(raw_hwnd, corner_preference);
}

#[cfg(windows)]
mod win_dwm {
    use super::WinBackdropPolicy;
    use aether_platform::PlatformError;
    use core::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    fn validate_hwnd(raw_hwnd: isize) -> Result<HWND, PlatformError> {
        if raw_hwnd == 0 {
            return Err(PlatformError::InvalidInput("HWND cannot be 0".to_string()));
        }
        let hwnd = HWND(raw_hwnd as *mut c_void);
        // SAFETY: `IsWindow` safely validates whether `hwnd` refers to a live Win32 window.
        if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
            return Err(PlatformError::InvalidInput(format!(
                "invalid Win32 HWND {raw_hwnd}"
            )));
        }
        Ok(hwnd)
    }

    pub fn apply_theme_attrs_best_effort(
        raw_hwnd: isize,
        use_dark_mode: bool,
        corner_preference: i32,
        backdrop_type: Option<i32>,
    ) {
        let Ok(hwnd) = validate_hwnd(raw_hwnd) else {
            return;
        };
        let dark = i32::from(use_dark_mode);
        // SAFETY: `hwnd` is validated via `IsWindow`; every pointer targets a live stack `i32` with size 4.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&corner_preference).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
            if let Some(backdrop) = backdrop_type {
                // Safe on Windows 10 (returns E_INVALIDARG and is ignored).
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    std::ptr::from_ref(&backdrop).cast::<c_void>(),
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
    }

    pub fn apply_backdrop(raw_hwnd: isize, policy: WinBackdropPolicy) -> Result<(), PlatformError> {
        let hwnd = validate_hwnd(raw_hwnd)?;
        let dark = i32::from(policy.immersive_dark_mode);
        let backdrop = policy.dwm_backdrop_type;

        // SAFETY: `hwnd` is validated via `IsWindow`; integer pointers have valid size `4`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| PlatformError::Internal(format!("DWM dark mode failed: {e}")))?;

            if policy.extend_glass_frame {
                let margins = MARGINS {
                    cxLeftWidth: -1,
                    cxRightWidth: -1,
                    cyTopHeight: -1,
                    cyBottomHeight: -1,
                };
                DwmExtendFrameIntoClientArea(hwnd, &margins)
                    .map_err(|e| PlatformError::Internal(format!("DwmExtendFrame failed: {e}")))?;
            }

            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                std::ptr::from_ref(&backdrop).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| PlatformError::Internal(format!("DWM backdrop failed: {e}")))?;
        }
        Ok(())
    }

    pub fn apply_corner_policy(raw_hwnd: isize, corner_pref: i32) -> Result<(), PlatformError> {
        let hwnd = validate_hwnd(raw_hwnd)?;
        // SAFETY: `hwnd` is validated via `IsWindow`; `corner_pref` is a 4-byte `i32`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&corner_pref).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| PlatformError::Internal(format!("DWM corner policy failed: {e}")))?;
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod win_dwm {
    use super::WinBackdropPolicy;
    use aether_platform::PlatformError;

    pub fn apply_backdrop(
        _raw_hwnd: isize,
        _policy: WinBackdropPolicy,
    ) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(
            "Win32 DWM is only available on Windows".to_string(),
        ))
    }

    pub fn apply_corner_policy(_raw_hwnd: isize, _corner_pref: i32) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(
            "Win32 DWM is only available on Windows".to_string(),
        ))
    }

    pub fn apply_theme_attrs_best_effort(
        _raw_hwnd: isize,
        _use_dark_mode: bool,
        _corner_preference: i32,
        _backdrop_type: Option<i32>,
    ) {
    }
}
