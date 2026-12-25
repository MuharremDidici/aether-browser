use aether_platform::{
    AppearanceMode, BackdropCapabilities, BackdropMaterial, NativeWindowHandle, OsKind,
    PlatformBackdrop, PlatformError, WindowCornerPolicy,
};
use std::collections::HashMap;
use std::sync::Mutex;

/// Active Linux display server protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxDisplaySession {
    Wayland,
    X11,
    Headless,
}

/// Detected desktop environment / compositor family for backdrop negotiation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxCompositorKind {
    KdeKwin,
    GnomeMutter,
    Wlroots,
    Generic,
}

/// Concrete compositor protocol action produced by [`LinuxBackdrop`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinuxBackdropPlan {
    /// Wayland `ext_background_effect_v1` blur region protocol.
    WaylandExtBackgroundEffectV1 {
        appearance: AppearanceMode,
        blur_enabled: bool,
    },
    /// KDE KWin blur-behind (`_KDE_NET_WM_BLUR_BEHIND_REGION` / `org_kde_kwin_blur_manager`).
    KdeBlurBehind {
        appearance: AppearanceMode,
        is_wayland: bool,
    },
    /// Zero-blur tonal fallback surface (always safe on X11 and unsupported Wayland compositors).
    TonalFallback { appearance: AppearanceMode },
    /// Solid opaque surface.
    OpaqueNone,
}

/// Detects [`LinuxDisplaySession`] and [`LinuxCompositorKind`] from environment variables.
pub fn detect_linux_display_from_env(
    xdg_session_type: Option<&str>,
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    xdg_current_desktop: Option<&str>,
) -> (LinuxDisplaySession, LinuxCompositorKind) {
    let session = match xdg_session_type
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("wayland") => LinuxDisplaySession::Wayland,
        Some("x11") => LinuxDisplaySession::X11,
        _ if wayland_display.is_some_and(|v| !v.trim().is_empty()) => LinuxDisplaySession::Wayland,
        _ if x11_display.is_some_and(|v| !v.trim().is_empty()) => LinuxDisplaySession::X11,
        _ => LinuxDisplaySession::Headless,
    };

    let desktop_lower = xdg_current_desktop.unwrap_or("").to_ascii_lowercase();
    let compositor = if desktop_lower.contains("kde") || desktop_lower.contains("plasma") {
        LinuxCompositorKind::KdeKwin
    } else if desktop_lower.contains("gnome") || desktop_lower.contains("ubuntu") {
        LinuxCompositorKind::GnomeMutter
    } else if desktop_lower.contains("sway")
        || desktop_lower.contains("hyprland")
        || desktop_lower.contains("wlroots")
        || desktop_lower.contains("river")
    {
        LinuxCompositorKind::Wlroots
    } else {
        LinuxCompositorKind::Generic
    };

    (session, compositor)
}

/// Linux [`PlatformBackdrop`] supporting Wayland `ext_background_effect_v1`, KDE blur, and X11 tonal fallback.
#[derive(Debug)]
pub struct LinuxBackdrop {
    session: LinuxDisplaySession,
    compositor: LinuxCompositorKind,
    supports_ext_background_effect_v1: bool,
    applied: Mutex<HashMap<NativeWindowHandle, LinuxBackdropPlan>>,
    corners: Mutex<HashMap<NativeWindowHandle, WindowCornerPolicy>>,
}

impl Default for LinuxBackdrop {
    fn default() -> Self {
        Self::new()
    }
}

impl LinuxBackdrop {
    /// Probes the current Linux environment for Wayland/X11 and compositor capabilities.
    pub fn new() -> Self {
        let session_env = std::env::var("XDG_SESSION_TYPE").ok();
        let wayland_env = std::env::var("WAYLAND_DISPLAY").ok();
        let display_env = std::env::var("DISPLAY").ok();
        let desktop_env = std::env::var("XDG_CURRENT_DESKTOP").ok();
        let (session, compositor) = detect_linux_display_from_env(
            session_env.as_deref(),
            wayland_env.as_deref(),
            display_env.as_deref(),
            desktop_env.as_deref(),
        );
        let supports_ext = session == LinuxDisplaySession::Wayland
            && matches!(
                compositor,
                LinuxCompositorKind::KdeKwin | LinuxCompositorKind::Wlroots
            );
        Self::with_session(session, compositor, supports_ext)
    }

    /// Creates a [`LinuxBackdrop`] with explicit session/compositor capabilities (useful for tests).
    pub fn with_session(
        session: LinuxDisplaySession,
        compositor: LinuxCompositorKind,
        supports_ext_background_effect_v1: bool,
    ) -> Self {
        Self {
            session,
            compositor,
            supports_ext_background_effect_v1,
            applied: Mutex::new(HashMap::new()),
            corners: Mutex::new(HashMap::new()),
        }
    }

    /// Plans the compositor action for `(material, appearance)` under the active session.
    pub fn plan_backdrop(
        &self,
        material: BackdropMaterial,
        appearance: AppearanceMode,
    ) -> Result<LinuxBackdropPlan, PlatformError> {
        match material {
            BackdropMaterial::None => Ok(LinuxBackdropPlan::OpaqueNone),
            BackdropMaterial::Tonal => Ok(LinuxBackdropPlan::TonalFallback { appearance }),
            BackdropMaterial::WaylandExtBackground => {
                if self.session == LinuxDisplaySession::Wayland
                    && self.supports_ext_background_effect_v1
                {
                    Ok(LinuxBackdropPlan::WaylandExtBackgroundEffectV1 {
                        appearance,
                        blur_enabled: true,
                    })
                } else if self.compositor == LinuxCompositorKind::KdeKwin {
                    Ok(LinuxBackdropPlan::KdeBlurBehind {
                        appearance,
                        is_wayland: self.session == LinuxDisplaySession::Wayland,
                    })
                } else if self.session == LinuxDisplaySession::X11 {
                    // X11 fallback degrades cleanly to zero-blur tonal surface.
                    Ok(LinuxBackdropPlan::TonalFallback { appearance })
                } else {
                    Err(PlatformError::Unsupported(
                        "Wayland ext_background_effect_v1 unavailable on current compositor"
                            .to_string(),
                    ))
                }
            }
            other => Err(PlatformError::Unsupported(format!(
                "{other:?} is not supported on Linux"
            ))),
        }
    }

    /// Returns the last planned backdrop action applied to `window`.
    pub fn applied_plan_for(&self, window: NativeWindowHandle) -> Option<LinuxBackdropPlan> {
        self.applied
            .lock()
            .ok()
            .and_then(|map| map.get(&window).cloned())
    }

    /// Returns the last corner policy applied to `window`.
    pub fn corner_policy_for(&self, window: NativeWindowHandle) -> Option<WindowCornerPolicy> {
        self.corners
            .lock()
            .ok()
            .and_then(|map| map.get(&window).copied())
    }
}

impl PlatformBackdrop for LinuxBackdrop {
    fn capabilities(&self) -> BackdropCapabilities {
        let mut supported = vec![BackdropMaterial::None, BackdropMaterial::Tonal];
        let translucent = (self.session == LinuxDisplaySession::Wayland
            && self.supports_ext_background_effect_v1)
            || self.compositor == LinuxCompositorKind::KdeKwin;
        if translucent {
            supported.push(BackdropMaterial::WaylandExtBackground);
        }
        let preferred = if self.session == LinuxDisplaySession::Wayland
            && self.supports_ext_background_effect_v1
        {
            BackdropMaterial::WaylandExtBackground
        } else {
            BackdropMaterial::Tonal
        };
        BackdropCapabilities {
            os_kind: OsKind::Linux,
            supports_translucent_backdrop: translucent,
            supports_corner_policy: self.session == LinuxDisplaySession::Wayland
                || self.compositor == LinuxCompositorKind::KdeKwin,
            supported_materials: supported,
            preferred_material: preferred,
        }
    }

    /// Validates target handle and reports unsupported until a live Wayland/X11 compositor
    /// binding is wired. Use [`Self::plan_backdrop`] for pure protocol negotiation.
    fn apply_backdrop(
        &self,
        window: NativeWindowHandle,
        material: BackdropMaterial,
        appearance: AppearanceMode,
    ) -> Result<(), PlatformError> {
        match window {
            NativeWindowHandle::WaylandSurface(0) => {
                return Err(PlatformError::InvalidInput(
                    "WaylandSurface pointer cannot be 0".to_string(),
                ));
            }
            NativeWindowHandle::X11Window(0) => {
                return Err(PlatformError::InvalidInput(
                    "X11Window XID cannot be 0".to_string(),
                ));
            }
            NativeWindowHandle::WaylandSurface(_)
            | NativeWindowHandle::X11Window(_)
            | NativeWindowHandle::Headless(_) => {}
            other => {
                return Err(PlatformError::Unsupported(format!(
                    "LinuxBackdrop cannot target {other:?}"
                )));
            }
        }

        let _plan = self.plan_backdrop(material, appearance)?;
        let _ = (&self.applied, &self.corners);
        Err(PlatformError::Unsupported(
            "live Linux Wayland/X11 backdrop compositor binding is not implemented; use plan_backdrop() for protocol negotiation".to_string(),
        ))
    }

    fn set_corner_policy(
        &self,
        window: NativeWindowHandle,
        _policy: WindowCornerPolicy,
    ) -> Result<(), PlatformError> {
        match window {
            NativeWindowHandle::WaylandSurface(0) => {
                return Err(PlatformError::InvalidInput(
                    "WaylandSurface pointer cannot be 0".to_string(),
                ));
            }
            NativeWindowHandle::X11Window(0) => {
                return Err(PlatformError::InvalidInput(
                    "X11Window XID cannot be 0".to_string(),
                ));
            }
            NativeWindowHandle::WaylandSurface(_)
            | NativeWindowHandle::X11Window(_)
            | NativeWindowHandle::Headless(_) => {}
            other => {
                return Err(PlatformError::Unsupported(format!(
                    "LinuxBackdrop cannot target {other:?}"
                )));
            }
        }
        Err(PlatformError::Unsupported(
            "live Linux window corner policy compositor binding is not implemented".to_string(),
        ))
    }
}
