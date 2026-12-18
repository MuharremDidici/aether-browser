//! Lean Win32 DWM compositor, synced theme palette, and frameless window hit-testing.
//!
//! All palette colors, DWM backdrop/corner policies, and `WM_NCHITTEST` hit-testing
//! constants align 1:1 with `crates/aether-app` (`compositor.rs`, `window_subclass.rs`)
//! and `src/renderer/src/index.css`.

pub mod compositor;
pub mod hit_test;
pub mod theme;

pub use compositor::{
    BackdropMaterial, CornerStyle, DwmWindowPolicy, NativeShellError, Win32DwmCompositor,
    WindowGeometryFlags,
};
pub use hit_test::{
    hit_test_frameless_window, hit_test_resize_border, resize_border_thickness_px, HitTestResult,
    ResizeEdge, ShellRect,
};
pub use theme::{
    wcag_contrast_ratio, ChromeStyle, PrivateOverride, Rgb8, ThemeModifiers, ThemePalette,
    ThemePreset,
};
