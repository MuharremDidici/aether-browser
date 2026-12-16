//! Native Rust Chrome Shell foundation for Aether Browser v3.0.
//!
//! This crate provides deterministic, pure-Rust browser chrome geometry,
//! Win32-aligned `WM_NCHITTEST` hit-testing, theme token resolution (including
//! AAA high-contrast and Eco reduced-motion modes), DWM compositor policy
//! derivation, and a sub-millisecond frame-budget benchmark harness.
//!
//! Geometry, borders, and color tokens align 1:1 with `aether-core`,
//! `aether-app` (`compositor.rs`, `window_subclass.rs`), and
//! `src/renderer/src/index.css`.

pub mod bench;
pub mod compositor;
pub mod d2d_backend;
pub mod hit_test;
pub mod layout;
pub mod theme;

pub use bench::{
    benchmark_shell_frames, run_native_frame_state_pass, run_shell_frame_pass, FrameBenchMetrics,
    FramePassOutput,
};
pub use compositor::{
    BackdropMaterial, CompositorBackend, CornerStyle, DwmWindowPolicy, NoopCompositor,
    RecordingCompositor, Win32DwmCompositor, WindowGeometryFlags,
};
pub use d2d_backend::{
    action_button_rects, compute_ntp_geometry, default_quick_links, is_internal_new_tab_url,
    nav_button_rects, tab_close_button_rect, D3dDriverKind, NativeD2dShellRenderer,
    NativeShellAction, NativeShellError, NativeShellFrameState, NativeShellQuickLink,
    NativeShellTabItem, NtpLayoutGeometry, RenderFrameStats, RenderTargetKind, SecurityBadgeState,
    ShellTheme, TunnelStatus,
};
pub use hit_test::{
    hit_test_frameless_window, hit_test_resize_border, hit_test_shell, hit_test_shell_logical,
    HitTestResult, ResizeEdge,
};
pub use layout::{
    ChromeStyle, InteractiveKind, InteractiveRegion, ShellLayout, ShellLayoutConfig, ShellRect,
    WindowControlRects,
};
pub use theme::{PrivateOverride, Rgba8, ShellThemeTokens, ThemeModifiers, ThemePreset};
