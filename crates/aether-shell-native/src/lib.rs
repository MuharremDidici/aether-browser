//! Native Win32 shell geometry, hit-testing, theme token, and DWM compositor foundation.
//!
//! This crate provides deterministic, pure-Rust browser chrome geometry,
//! Win32-aligned `WM_NCHITTEST` hit-testing, theme token resolution (including
//! AAA high-contrast and Eco reduced-motion modes), Windows 11 DWM Mica /
//! rounded-corner compositor policy & application, and a sub-millisecond
//! frame-budget benchmark harness.
//!
//! Geometry, borders, and color tokens align 1:1 with `aether-core`,
//! `aether-app` (`compositor.rs`, `window_subclass.rs`), and
//! `src/renderer/src/index.css`.

pub mod bench;
pub mod compositor;
pub mod hit_test;
pub mod layout;
pub mod theme;

pub use bench::{benchmark_shell_frames, run_shell_frame_pass, FrameBenchMetrics, FramePassOutput};
pub use compositor::{
    BackdropMaterial, CompositorBackend, CornerStyle, DwmWindowPolicy, NativeShellError,
    NoopCompositor, RecordingCompositor, Win32DwmCompositor, WindowGeometryFlags,
};
pub use hit_test::{
    hit_test_frameless_window, hit_test_resize_border, hit_test_shell, hit_test_shell_logical,
    hit_test_split_pane_n, HitTestResult, ResizeEdge,
};
pub use layout::{
    compute_split_bounds_n, ChromeStyle, InteractiveKind, InteractiveRegion, ShellLayout,
    ShellLayoutConfig, ShellRect, SplitBoundsN, WindowControlRects,
};
pub use theme::{PrivateOverride, Rgba8, ShellThemeTokens, ThemeModifiers, ThemePreset};
