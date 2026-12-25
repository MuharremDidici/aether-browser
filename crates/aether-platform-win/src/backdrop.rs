use aether_platform::{
    AppearanceMode, BackdropCapabilities, BackdropMaterial, NativeWindowHandle, OsKind,
    PlatformBackdrop, PlatformError, WindowCornerPolicy,
};

/// Minimum Windows 11 OS build number (`22000`) supporting rounded corners (`DWMWA_WINDOW_CORNER_PREFERENCE`).
pub const WINDOWS_11_MIN_BUILD: u32 = 22_000;

/// Minimum Windows 11 22H2 OS build number (`22621`) supporting `DWMWA_SYSTEMBACKDROP_TYPE`.
pub const WINDOWS_11_22H2_MIN_BUILD: u32 = 22_621;

/// Returns `true` when `(major, build)` corresponds to Windows 11 or newer.
#[inline]
pub const fn is_windows_11_build_or_newer(major_version: u32, build_number: u32) -> bool {
    major_version > 10 || (major_version == 10 && build_number >= WINDOWS_11_MIN_BUILD)
}

/// Returns `true` when `(major, build)` supports `DWMWA_SYSTEMBACKDROP_TYPE` (Win11 22H2 build >= 22621).
#[inline]
pub const fn is_windows_11_22h2_or_newer(major_version: u32, build_number: u32) -> bool {
    major_version > 10 || (major_version == 10 && build_number >= WINDOWS_11_22H2_MIN_BUILD)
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

/// Derives Win32 DWM backdrop policy and validates material support against `supports_system_backdrop`
/// (Windows 11 22H2 build >= 22621).
pub fn derive_win_backdrop_policy(
    supports_system_backdrop: bool,
    material: BackdropMaterial,
    appearance: AppearanceMode,
) -> Result<WinBackdropPolicy, PlatformError> {
    let dwm_backdrop_type = match material {
        BackdropMaterial::None | BackdropMaterial::Tonal => 1,
        BackdropMaterial::Mica if supports_system_backdrop => 2,
        BackdropMaterial::MicaAlt if supports_system_backdrop => 4,
        BackdropMaterial::Acrylic if supports_system_backdrop => 3,
        BackdropMaterial::Mica | BackdropMaterial::MicaAlt | BackdropMaterial::Acrylic => {
            return Err(PlatformError::Unsupported(
                "Mica/MicaAlt/Acrylic system backdrops require Windows 11 22H2 build >= 22621"
                    .to_string(),
            ));
        }
        BackdropMaterial::LiquidGlass | BackdropMaterial::WaylandExtBackground => {
            return Err(PlatformError::Unsupported(format!(
                "{material:?} is not supported on Windows"
            )));
        }
    };

    let immersive_dark_mode = match appearance {
        AppearanceMode::Dark => true,
        AppearanceMode::Light => false,
        AppearanceMode::System => query_windows_apps_dark_mode(),
    };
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

/// Queries Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.
/// Returns `true` when dark mode is active (defaults to `true` on read error or non-Windows).
pub fn query_windows_apps_dark_mode() -> bool {
    #[cfg(windows)]
    {
        use core::ffi::c_void;
        const HKEY_CURRENT_USER: isize = -2_147_483_647;
        const RRF_RT_REG_DWORD: u32 = 0x0000_0010;

        #[link(name = "advapi32")]
        extern "system" {
            fn RegGetValueW(
                hkey: isize,
                lp_sub_key: *const u16,
                lp_value: *const u16,
                dw_flags: u32,
                pdw_type: *mut u32,
                pv_data: *mut c_void,
                pcb_data: *mut u32,
            ) -> i32;
        }

        let subkey: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                .encode_utf16()
                .collect();
        let value_name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let mut data: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        // SAFETY: `subkey` and `value_name` are NUL-terminated UTF-16; `data` is a writable stack `u32` of size 4.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value_name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                std::ptr::from_mut(&mut data).cast::<c_void>(),
                &mut size,
            )
        };
        if status == 0 {
            return data == 0;
        }
        true
    }
    #[cfg(not(windows))]
    {
        true
    }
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

/// Builds [`BackdropCapabilities`] for a Windows host with `supports_system_backdrop` (Win11 22H2 build >= 22621).
pub fn win_backdrop_capabilities(supports_system_backdrop: bool) -> BackdropCapabilities {
    let mut supported_materials = vec![BackdropMaterial::None, BackdropMaterial::Tonal];
    if supports_system_backdrop {
        supported_materials.extend([
            BackdropMaterial::Mica,
            BackdropMaterial::MicaAlt,
            BackdropMaterial::Acrylic,
        ]);
    }

    BackdropCapabilities {
        os_kind: OsKind::Windows,
        supports_translucent_backdrop: supports_system_backdrop,
        supports_corner_policy: supports_system_backdrop,
        supported_materials,
        preferred_material: if supports_system_backdrop {
            BackdropMaterial::Mica
        } else {
            BackdropMaterial::Tonal
        },
    }
}

/// Windows 11 DWM compositor [`PlatformBackdrop`] implementation.
#[derive(Debug, Clone)]
pub struct WinBackdrop {
    supports_system_backdrop: bool,
    supports_corner_policy: bool,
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
            supports_system_backdrop: is_windows_11_22h2_or_newer(major, build),
            supports_corner_policy: is_windows_11_build_or_newer(major, build),
        }
    }

    /// Creates a [`WinBackdrop`] with an explicit capability override for tests.
    #[cfg(test)]
    pub(crate) fn with_win11_override(is_win11_22h2: bool) -> Self {
        Self {
            supports_system_backdrop: is_win11_22h2,
            supports_corner_policy: is_win11_22h2,
        }
    }
}

impl PlatformBackdrop for WinBackdrop {
    fn capabilities(&self) -> BackdropCapabilities {
        let mut caps = win_backdrop_capabilities(self.supports_system_backdrop);
        caps.supports_corner_policy = self.supports_corner_policy;
        caps
    }

    fn apply_backdrop(
        &self,
        window: NativeWindowHandle,
        material: BackdropMaterial,
        appearance: AppearanceMode,
    ) -> Result<(), PlatformError> {
        let policy =
            derive_win_backdrop_policy(self.supports_system_backdrop, material, appearance)?;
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

/// Error returned by direct checked Win32 DWM attribute helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DwmError {
    /// `HWND` is null or does not refer to a live Win32 window.
    InvalidHwnd,
    /// DWM APIs are unavailable on the current platform.
    UnsupportedPlatform,
    /// A Win32 DWM API returned a failing `HRESULT`.
    CallFailed {
        /// Win32 API operation name.
        operation: &'static str,
        /// Raw `HRESULT` integer code.
        hresult: i32,
    },
}

impl std::fmt::Display for DwmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidHwnd => f.write_str("invalid or null HWND"),
            Self::UnsupportedPlatform => f.write_str("Win32 DWM is only available on Windows"),
            Self::CallFailed { operation, hresult } => {
                write!(f, "{operation} failed with HRESULT 0x{:08X}", *hresult as u32)
            }
        }
    }
}

impl std::error::Error for DwmError {}

impl From<DwmError> for PlatformError {
    fn from(err: DwmError) -> Self {
        match err {
            DwmError::InvalidHwnd => PlatformError::InvalidInput(err.to_string()),
            DwmError::UnsupportedPlatform => PlatformError::Unsupported(err.to_string()),
            DwmError::CallFailed { .. } => PlatformError::Internal(err.to_string()),
        }
    }
}

/// Applies `DWMWA_USE_IMMERSIVE_DARK_MODE` to a validated live Win32 `HWND`.
pub fn apply_dark_mode(raw_hwnd: isize, use_dark_mode: bool) -> Result<(), DwmError> {
    win_dwm::apply_dark_mode(raw_hwnd, use_dark_mode)
}

/// Applies `DWMWA_WINDOW_CORNER_PREFERENCE` (`DWMWCP_*`) to a validated live Win32 `HWND`.
pub fn apply_corner_style(raw_hwnd: isize, corner_preference: i32) -> Result<(), DwmError> {
    win_dwm::apply_corner_style(raw_hwnd, corner_preference)
}

/// Applies `DWMWA_SYSTEMBACKDROP_TYPE` (`DWMSBT_*`) to a validated live Win32 `HWND`.
/// Gracefully returns `Ok(())` on Windows 10 where DWM returns `E_INVALIDARG`.
pub fn apply_backdrop(raw_hwnd: isize, backdrop_type: i32) -> Result<(), DwmError> {
    win_dwm::apply_backdrop_type(raw_hwnd, backdrop_type)
}

/// Calls `DwmExtendFrameIntoClientArea` with explicit margins on a validated live Win32 `HWND`.
pub fn extend_frame_into_client_area(
    raw_hwnd: isize,
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
) -> Result<(), DwmError> {
    win_dwm::extend_frame(raw_hwnd, left, right, top, bottom)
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
    let _ = win_dwm::apply_corner_style(raw_hwnd, corner_preference);
}

#[cfg(windows)]
mod win_dwm {
    use super::{DwmError, WinBackdropPolicy};
    use core::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    fn validate_hwnd(raw_hwnd: isize) -> Result<HWND, DwmError> {
        if raw_hwnd == 0 {
            return Err(DwmError::InvalidHwnd);
        }
        let hwnd = HWND(raw_hwnd as *mut c_void);
        // SAFETY: `IsWindow` safely validates whether `hwnd` refers to a live Win32 window.
        if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
            return Err(DwmError::InvalidHwnd);
        }
        Ok(hwnd)
    }

    pub fn apply_dark_mode(raw_hwnd: isize, use_dark_mode: bool) -> Result<(), DwmError> {
        let hwnd = validate_hwnd(raw_hwnd)?;
        let dark = i32::from(use_dark_mode);
        // SAFETY: `hwnd` is validated via `IsWindow`; `dark` is a valid stack `i32`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| DwmError::CallFailed {
                operation: "DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)",
                hresult: e.code().0,
            })
        }
    }

    pub fn apply_corner_style(raw_hwnd: isize, corner_pref: i32) -> Result<(), DwmError> {
        let hwnd = validate_hwnd(raw_hwnd)?;
        // SAFETY: `hwnd` is validated via `IsWindow`; `corner_pref` is a 4-byte `i32`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&corner_pref).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| DwmError::CallFailed {
                operation: "DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE)",
                hresult: e.code().0,
            })
        }
    }

    pub fn apply_backdrop_type(raw_hwnd: isize, backdrop: i32) -> Result<(), DwmError> {
        let hwnd = validate_hwnd(raw_hwnd)?;
        // SAFETY: `hwnd` is validated via `IsWindow`; `backdrop` is a 4-byte `i32`.
        let res = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                std::ptr::from_ref(&backdrop).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        if let Err(err) = res {
            // Windows 10 returns E_INVALIDARG (0x80070057) for DWMWA_SYSTEMBACKDROP_TYPE.
            const E_INVALIDARG: i32 = -2147024809_i32;
            if err.code().0 != E_INVALIDARG {
                return Err(DwmError::CallFailed {
                    operation: "DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)",
                    hresult: err.code().0,
                });
            }
        }
        Ok(())
    }

    pub fn extend_frame(
        raw_hwnd: isize,
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    ) -> Result<(), DwmError> {
        let hwnd = validate_hwnd(raw_hwnd)?;
        let margins = MARGINS {
            cxLeftWidth: left,
            cxRightWidth: right,
            cyTopHeight: top,
            cyBottomHeight: bottom,
        };
        // SAFETY: `hwnd` is validated via `IsWindow` and `&margins` is a valid stack `MARGINS`.
        unsafe {
            DwmExtendFrameIntoClientArea(hwnd, &margins).map_err(|e| DwmError::CallFailed {
                operation: "DwmExtendFrameIntoClientArea",
                hresult: e.code().0,
            })
        }
    }

    pub fn apply_theme_attrs_best_effort(
        raw_hwnd: isize,
        use_dark_mode: bool,
        corner_preference: i32,
        backdrop_type: Option<i32>,
    ) {
        if validate_hwnd(raw_hwnd).is_err() {
            return;
        }
        let _ = apply_dark_mode(raw_hwnd, use_dark_mode);
        let _ = apply_corner_style(raw_hwnd, corner_preference);
        if let Some(backdrop) = backdrop_type {
            // Safe on Windows 10 (returns E_INVALIDARG and is ignored).
            let _ = apply_backdrop_type(raw_hwnd, backdrop);
        }
    }

    pub fn apply_backdrop(raw_hwnd: isize, policy: WinBackdropPolicy) -> Result<(), aether_platform::PlatformError> {
        apply_dark_mode(raw_hwnd, policy.immersive_dark_mode)?;
        let m = if policy.extend_glass_frame { -1 } else { 0 };
        extend_frame(raw_hwnd, m, m, m, m)?;
        let hwnd = validate_hwnd(raw_hwnd)?;
        let backdrop = policy.dwm_backdrop_type;
        // SAFETY: `hwnd` is validated via `IsWindow`; `backdrop` is a 4-byte `i32`.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                std::ptr::from_ref(&backdrop).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| aether_platform::PlatformError::Internal(format!("DWM backdrop failed: {e}")))?;
        }
        Ok(())
    }

    pub fn apply_corner_policy(raw_hwnd: isize, corner_pref: i32) -> Result<(), aether_platform::PlatformError> {
        apply_corner_style(raw_hwnd, corner_pref).map_err(Into::into)
    }
}

#[cfg(not(windows))]
mod win_dwm {
    use super::{DwmError, WinBackdropPolicy};
    use aether_platform::PlatformError;

    pub fn apply_dark_mode(raw_hwnd: isize, _use_dark_mode: bool) -> Result<(), DwmError> {
        if raw_hwnd == 0 {
            return Err(DwmError::InvalidHwnd);
        }
        Err(DwmError::UnsupportedPlatform)
    }

    pub fn apply_corner_style(raw_hwnd: isize, _corner_pref: i32) -> Result<(), DwmError> {
        if raw_hwnd == 0 {
            return Err(DwmError::InvalidHwnd);
        }
        Err(DwmError::UnsupportedPlatform)
    }

    pub fn apply_backdrop_type(raw_hwnd: isize, _backdrop: i32) -> Result<(), DwmError> {
        if raw_hwnd == 0 {
            return Err(DwmError::InvalidHwnd);
        }
        Err(DwmError::UnsupportedPlatform)
    }

    pub fn extend_frame(
        raw_hwnd: isize,
        _left: i32,
        _right: i32,
        _top: i32,
        _bottom: i32,
    ) -> Result<(), DwmError> {
        if raw_hwnd == 0 {
            return Err(DwmError::InvalidHwnd);
        }
        Err(DwmError::UnsupportedPlatform)
    }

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
