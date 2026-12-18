//! Native Win32 DWM compositor, shell layout solver, synced theme tokens, and frameless
//! window hit-testing.
//!
//! All palette colors, layout dimensions, DWM backdrop/corner policies, and `WM_NCHITTEST`
//! hit-testing constants align 1:1 with `crates/aether-app` (`compositor.rs`,
//! `window_subclass.rs`), `crates/aether-chrome-gpui`, and `src/renderer/src/index.css`.

pub mod compositor;
pub mod hit_test;
pub mod layout;
pub mod theme;

pub use compositor::{
    BackdropMaterial, CornerStyle, DwmWindowPolicy, NativeShellError, Win32DwmCompositor,
    WindowGeometryFlags,
};
pub use hit_test::{
    hit_test_frameless_window, hit_test_resize_border, hit_test_shell, hit_test_shell_logical,
    hit_test_split_pane_n, resize_border_thickness_px, HitTestResult, ResizeEdge,
};
pub use layout::{
    compute_split_bounds_n, ChromeStyle, InteractiveKind, InteractiveRegion, ShellLayout,
    ShellLayoutConfig, ShellRect, SplitBoundsN, WindowControlRects,
};
pub use theme::{
    wcag_contrast_ratio, PrivateOverride, Rgb8, Rgba8, ShellThemeTokens, ThemeModifiers,
    ThemePalette, ThemePreset,
};
