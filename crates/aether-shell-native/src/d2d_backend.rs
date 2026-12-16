//! Windows GPU-composited shell renderer (D3D11 + DXGI + Direct2D + DirectWrite
//! + DirectComposition) and Win32 DWM compositor implementation.
//!
//! Pure-Rust frame state (`NativeShellFrameState`, `NativeShellTabItem`,
//! `NativeShellQuickLink`, `NativeShellAction`), sub-component hit-test geometry,
//! and native New Tab Page layout remain platform-independent so unit tests and
//! frame benchmarks execute deterministically on any host.

use crate::compositor::{BackdropMaterial, CompositorBackend, CornerStyle, DwmWindowPolicy};
use crate::hit_test::{hit_test_shell, HitTestResult};
use crate::layout::{InteractiveKind, ShellLayout, ShellLayoutConfig, ShellRect};
use crate::theme::{Rgba8, ShellThemeTokens};
use aether_core::models::INTERNAL_NEW_TAB_URL;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Canonical alias for the resolved native shell color/motion palette.
pub type ShellTheme = ShellThemeTokens;

/// Errors returned by Win32 DWM or Direct2D/D3D11/DirectComposition initialization and rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeShellError {
    /// A null or invalid `HWND` (`0`) was passed to a window-bound API.
    InvalidHwnd,
    /// Invalid viewport dimensions or DPI scale.
    InvalidViewport,
    /// Underlying Win32/COM HRESULT failure with context.
    Win32CallFailed {
        operation: &'static str,
        hresult: i32,
    },
    /// Platform unsupported (non-Windows stub).
    UnsupportedPlatform,
}

impl fmt::Display for NativeShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHwnd => write!(f, "invalid or null HWND"),
            Self::InvalidViewport => write!(f, "invalid viewport dimensions"),
            Self::Win32CallFailed { operation, hresult } => {
                write!(f, "{operation} failed with HRESULT 0x{hresult:08X}")
            }
            Self::UnsupportedPlatform => write!(f, "Win32 Direct2D backend requires Windows"),
        }
    }
}

impl std::error::Error for NativeShellError {}

/// Tab metadata rendered by the native shell tab strip or vertical tab rail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeShellTabItem {
    pub id: String,
    pub title: String,
    pub url: String,
    pub is_active: bool,
    pub is_pinned: bool,
    pub is_loading: bool,
    pub is_private: bool,
    pub is_muted: bool,
    pub is_audible: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

impl NativeShellTabItem {
    /// Creates a standard non-pinned, non-private tab item.
    pub fn new(id: impl Into<String>, title: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            url: url.into(),
            is_active: false,
            is_pinned: false,
            is_loading: false,
            is_private: false,
            is_muted: false,
            is_audible: false,
            can_go_back: false,
            can_go_forward: false,
        }
    }

    /// Returns `true` when this tab points to the internal `aether://newtab` page.
    #[inline]
    pub fn is_new_tab_page(&self) -> bool {
        is_internal_new_tab_url(&self.url)
    }
}

/// Quick-access tile displayed on the zero-WebView2 native New Tab Page canvas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeShellQuickLink {
    pub id: String,
    pub title: String,
    pub url: String,
    pub icon_label: String,
}

impl NativeShellQuickLink {
    /// Creates a new quick link tile descriptor.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        url: impl Into<String>,
        icon_label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            url: url.into(),
            icon_label: icon_label.into(),
        }
    }
}

/// Default quick-access tiles for the native New Tab Page canvas.
pub fn default_quick_links() -> Vec<NativeShellQuickLink> {
    vec![
        NativeShellQuickLink::new("ql-search", "DuckDuckGo", "https://duckduckgo.com", "D"),
        NativeShellQuickLink::new("ql-wiki", "Wikipedia", "https://www.wikipedia.org", "W"),
        NativeShellQuickLink::new("ql-github", "GitHub", "https://github.com", "G"),
        NativeShellQuickLink::new("ql-docs", "Docs.rs", "https://docs.rs", "R"),
    ]
}

/// Returns `true` when `url` targets the internal New Tab Page (`aether://newtab`).
#[inline]
pub fn is_internal_new_tab_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.eq_ignore_ascii_case(INTERNAL_NEW_TAB_URL)
        || trimmed.starts_with("aether://newtab/")
        || trimmed.starts_with("aether://newtab?")
}

/// High-level semantic action emitted when interacting with the native shell chrome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeShellAction {
    Back,
    Forward,
    Reload,
    StopLoading,
    Home,
    OmniboxFocus,
    OmniboxBlur,
    OmniboxInput(String),
    OmniboxSubmit(String),
    TabSelect(String),
    TabClose(String),
    NewTab,
    ToggleSidebar,
    TogglePrivate,
    OpenShield,
    OpenTunnel,
    OpenVault,
    OpenSettings,
    WindowMinimize,
    WindowMaximize,
    WindowClose,
    NavigateUrl(String),
    ActivateQuickLink(String),
}

/// Tunnel connection state shown in the Omnibox security cluster and New Tab privacy bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TunnelStatus {
    #[default]
    Disconnected,
    Connecting,
    ConnectedQuic,
    ConnectedTor,
}

impl TunnelStatus {
    /// Short badge label rendered inside the native Omnibox or NTP status chip.
    #[inline]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Disconnected => "DIRECT",
            Self::Connecting => "SYNC",
            Self::ConnectedQuic => "QUIC",
            Self::ConnectedTor => "TOR",
        }
    }
}

/// Security and privacy badge summary for the active tab and global Shield/Tunnel counters.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SecurityBadgeState {
    pub is_https: bool,
    pub is_internal: bool,
    pub shield_enabled: bool,
    pub shield_blocked_count: u64,
    pub tunnel_status: TunnelStatus,
    pub trackers_blocked_total: u64,
    pub ads_blocked_total: u64,
}

/// Pure-Rust retained frame state consumed by [`NativeD2dShellRenderer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeShellFrameState {
    pub tabs: Vec<NativeShellTabItem>,
    pub active_tab_id: Option<String>,
    pub active_url: String,
    pub active_title: String,
    pub security: SecurityBadgeState,
    pub theme: ShellTheme,
    pub hover_target: Option<HitTestResult>,
    pub pressed_target: Option<HitTestResult>,
    pub hovered_tab_close_index: Option<usize>,
    pub omnibox_text: String,
    pub omnibox_focused: bool,
    pub omnibox_caret_pos: usize,
    pub active_tab_is_ntp: bool,
    pub ntp_search_text: String,
    pub ntp_search_focused: bool,
    pub quick_links: Vec<NativeShellQuickLink>,
    pub layout_config: ShellLayoutConfig,
    pub sidebar_open: bool,
    pub is_private: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_loading: bool,
}

impl Default for NativeShellFrameState {
    fn default() -> Self {
        let mut initial_tab = NativeShellTabItem::new("tab-1", "New Tab", INTERNAL_NEW_TAB_URL);
        initial_tab.is_active = true;
        Self {
            tabs: vec![initial_tab],
            active_tab_id: Some("tab-1".to_string()),
            active_url: INTERNAL_NEW_TAB_URL.to_string(),
            active_title: "New Tab".to_string(),
            security: SecurityBadgeState {
                is_https: false,
                is_internal: true,
                shield_enabled: true,
                shield_blocked_count: 0,
                tunnel_status: TunnelStatus::Disconnected,
                trackers_blocked_total: 0,
                ads_blocked_total: 0,
            },
            theme: ShellThemeTokens::resolve(Default::default(), Default::default()),
            hover_target: None,
            pressed_target: None,
            hovered_tab_close_index: None,
            omnibox_text: String::new(),
            omnibox_focused: false,
            omnibox_caret_pos: 0,
            active_tab_is_ntp: true,
            ntp_search_text: String::new(),
            ntp_search_focused: false,
            quick_links: default_quick_links(),
            layout_config: ShellLayoutConfig::default(),
            sidebar_open: false,
            is_private: false,
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
        }
    }
}

impl NativeShellFrameState {
    /// Synchronizes active tab metadata (`active_url`, `active_title`, `active_tab_is_ntp`,
    /// navigation flags, and `omnibox_text` when unfocused) from `tabs` and `active_tab_id`.
    pub fn sync_from_active_tab(&mut self) {
        let active = self
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .or_else(|| self.tabs.iter().find(|t| t.is_active))
            .or_else(|| self.tabs.first());

        if let Some(tab) = active {
            self.active_tab_id = Some(tab.id.clone());
            self.active_url = tab.url.clone();
            self.active_title = tab.title.clone();
            self.active_tab_is_ntp = tab.is_new_tab_page();
            self.can_go_back = tab.can_go_back;
            self.can_go_forward = tab.can_go_forward;
            self.is_loading = tab.is_loading;
            self.security.is_internal = tab.url.starts_with("aether://");
            self.security.is_https = tab.url.starts_with("https://");
            if !self.omnibox_focused {
                self.omnibox_text = if self.active_tab_is_ntp {
                    String::new()
                } else {
                    tab.url.clone()
                };
                self.omnibox_caret_pos = self.omnibox_text.chars().count();
            }
        }
    }

    /// Solves the deterministic [`ShellLayout`] synchronized to `self.tabs.len()`.
    pub fn solve_layout(&self) -> ShellLayout {
        let mut cfg = self.layout_config;
        cfg.tab_count = self.tabs.len();
        cfg.pinned_count = self.tabs.iter().filter(|t| t.is_pinned).count();
        ShellLayout::solve(&cfg)
    }

    /// Executes synchronous `WM_NCHITTEST` hit-testing at physical client coordinates.
    #[inline]
    pub fn hit_test(&self, layout: &ShellLayout, phys_x: i32, phys_y: i32) -> HitTestResult {
        hit_test_shell(layout, phys_x, phys_y)
    }

    /// Resolves a physical client click point `(phys_x, phys_y)` into a concrete [`NativeShellAction`].
    pub fn resolve_action_at(
        &self,
        layout: &ShellLayout,
        phys_x: i32,
        phys_y: i32,
    ) -> Option<NativeShellAction> {
        let hit = hit_test_shell(layout, phys_x, phys_y);
        let scale = layout.dpi_scale.max(0.5);
        let lx = (phys_x as f32) / scale;
        let ly = (phys_y as f32) / scale;

        match hit {
            HitTestResult::MinimizeButton => Some(NativeShellAction::WindowMinimize),
            HitTestResult::MaximizeButton => Some(NativeShellAction::WindowMaximize),
            HitTestResult::CloseButton => Some(NativeShellAction::WindowClose),
            HitTestResult::ClientInteractive(InteractiveKind::Omnibox) => {
                Some(NativeShellAction::OmniboxFocus)
            }
            HitTestResult::ClientInteractive(InteractiveKind::NewTabButton) => {
                Some(NativeShellAction::NewTab)
            }
            HitTestResult::ClientInteractive(InteractiveKind::VerticalRailToggle) => {
                Some(NativeShellAction::ToggleSidebar)
            }
            HitTestResult::ClientInteractive(InteractiveKind::Tab(idx)) => {
                let tab = self.tabs.get(idx)?;
                let tab_rect = layout.tab_rects.get(idx)?;
                if let Some(close_rect) = tab_close_button_rect(*tab_rect, tab.is_pinned) {
                    if close_rect.contains(lx, ly) {
                        return Some(NativeShellAction::TabClose(tab.id.clone()));
                    }
                }
                Some(NativeShellAction::TabSelect(tab.id.clone()))
            }
            HitTestResult::ClientInteractive(InteractiveKind::NavigationCluster) => {
                let nav_rect = find_region_rect(layout, InteractiveKind::NavigationCluster)?;
                let [back, forward, reload] = nav_button_rects(nav_rect);
                if back.contains(lx, ly) {
                    Some(NativeShellAction::Back)
                } else if forward.contains(lx, ly) {
                    Some(NativeShellAction::Forward)
                } else if reload.contains(lx, ly) {
                    if self.is_loading {
                        Some(NativeShellAction::StopLoading)
                    } else {
                        Some(NativeShellAction::Reload)
                    }
                } else {
                    None
                }
            }
            HitTestResult::ClientInteractive(InteractiveKind::ActionPill) => {
                let action_rect = find_region_rect(layout, InteractiveKind::ActionPill)?;
                let [shield, vault, sidebar, settings] = action_button_rects(action_rect);
                if shield.contains(lx, ly) {
                    Some(NativeShellAction::OpenShield)
                } else if vault.contains(lx, ly) {
                    Some(NativeShellAction::OpenVault)
                } else if sidebar.contains(lx, ly) {
                    Some(NativeShellAction::ToggleSidebar)
                } else if settings.contains(lx, ly) {
                    Some(NativeShellAction::OpenSettings)
                } else {
                    None
                }
            }
            HitTestResult::ClientInteractive(InteractiveKind::WorkspaceBadge) => {
                Some(NativeShellAction::TogglePrivate)
            }
            HitTestResult::ClientContent if self.active_tab_is_ntp => {
                let ntp = compute_ntp_geometry(layout, self.quick_links.len());
                if ntp.search_box.contains(lx, ly) {
                    return Some(NativeShellAction::OmniboxFocus);
                }
                for (idx, tile_rect) in ntp.quick_link_tiles.iter().enumerate() {
                    if tile_rect.contains(lx, ly) {
                        if let Some(link) = self.quick_links.get(idx) {
                            return Some(NativeShellAction::ActivateQuickLink(link.id.clone()));
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }
}

#[inline]
fn find_region_rect(layout: &ShellLayout, kind: InteractiveKind) -> Option<ShellRect> {
    layout
        .interactive_exclusions
        .iter()
        .find(|r| r.kind == kind)
        .map(|r| r.rect)
}

/// Sub-rectangle for a tab's close (`×`) button in logical DIPs, or `None` if pinned/too narrow.
#[inline]
pub fn tab_close_button_rect(tab_rect: ShellRect, is_pinned: bool) -> Option<ShellRect> {
    if is_pinned || tab_rect.width < 56.0 || tab_rect.height < 18.0 {
        return None;
    }
    let size = 16.0_f32;
    let x = (tab_rect.right() - size - 6.0).max(tab_rect.x + 2.0);
    let y = tab_rect.y + (tab_rect.height - size) * 0.5;
    Some(ShellRect::new(x, y, size, size))
}

/// Splits `NavigationCluster` rectangle into `[Back, Forward, Reload]` button bounds.
#[inline]
pub fn nav_button_rects(nav_rect: ShellRect) -> [ShellRect; 3] {
    if nav_rect.is_empty() {
        return [ShellRect::empty(); 3];
    }
    let w = (nav_rect.width / 3.0).max(0.0);
    [
        ShellRect::new(nav_rect.x, nav_rect.y, w, nav_rect.height),
        ShellRect::new(nav_rect.x + w, nav_rect.y, w, nav_rect.height),
        ShellRect::new(
            nav_rect.x + 2.0 * w,
            nav_rect.y,
            (nav_rect.width - 2.0 * w).max(0.0),
            nav_rect.height,
        ),
    ]
}

/// Splits `ActionPill` rectangle into `[Shield, Vault, Sidebar, Settings]` button bounds.
#[inline]
pub fn action_button_rects(action_rect: ShellRect) -> [ShellRect; 4] {
    if action_rect.is_empty() {
        return [ShellRect::empty(); 4];
    }
    let w = (action_rect.width / 4.0).max(0.0);
    [
        ShellRect::new(action_rect.x, action_rect.y, w, action_rect.height),
        ShellRect::new(action_rect.x + w, action_rect.y, w, action_rect.height),
        ShellRect::new(
            action_rect.x + 2.0 * w,
            action_rect.y,
            w,
            action_rect.height,
        ),
        ShellRect::new(
            action_rect.x + 3.0 * w,
            action_rect.y,
            (action_rect.width - 3.0 * w).max(0.0),
            action_rect.height,
        ),
    ]
}

/// Deterministic layout geometry for the zero-WebView2 native New Tab Page canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct NtpLayoutGeometry {
    pub canvas: ShellRect,
    pub wordmark_rect: ShellRect,
    pub stats_pill: ShellRect,
    pub search_box: ShellRect,
    pub quick_link_tiles: Vec<ShellRect>,
}

/// Computes deterministic logical DIP geometry for the native New Tab Page canvas.
pub fn compute_ntp_geometry(layout: &ShellLayout, quick_link_count: usize) -> NtpLayoutGeometry {
    let left = layout.content_insets.left.max(0) as f32;
    let top = layout.content_insets.top.max(0) as f32;
    let width = (layout.viewport_width - left).max(0.0);
    let height = (layout.viewport_height - top).max(0.0);
    let canvas = ShellRect::new(left, top, width, height);

    if canvas.is_empty() {
        return NtpLayoutGeometry {
            canvas,
            wordmark_rect: ShellRect::empty(),
            stats_pill: ShellRect::empty(),
            search_box: ShellRect::empty(),
            quick_link_tiles: Vec::new(),
        };
    }

    let center_x = canvas.x + canvas.width * 0.5;
    let base_y = canvas.y + (canvas.height * 0.18).clamp(24.0, 140.0);

    let wordmark_w = (canvas.width - 32.0).clamp(0.0, 360.0);
    let wordmark_rect = ShellRect::new(center_x - wordmark_w * 0.5, base_y, wordmark_w, 46.0);

    let stats_w = (canvas.width - 32.0).clamp(0.0, 440.0);
    let stats_pill = ShellRect::new(
        center_x - stats_w * 0.5,
        wordmark_rect.bottom() + 12.0,
        stats_w,
        30.0,
    );

    let search_w = (canvas.width - 48.0).clamp(0.0, 560.0);
    let search_box = ShellRect::new(
        center_x - search_w * 0.5,
        stats_pill.bottom() + 24.0,
        search_w,
        46.0,
    );

    let tile_count = quick_link_count.min(8);
    let mut quick_link_tiles = Vec::with_capacity(tile_count);
    if tile_count > 0 && canvas.width >= 120.0 {
        let gap = 12.0_f32;
        let max_cols = ((canvas.width - 48.0) / 112.0).floor().max(1.0) as usize;
        let cols = tile_count.min(max_cols).min(4);
        let tile_w = 104.0_f32.min((canvas.width - 48.0) / (cols as f32));
        let tile_h = 84.0_f32;
        let row_w = (cols as f32) * tile_w + ((cols.saturating_sub(1)) as f32) * gap;
        let start_x = center_x - row_w * 0.5;
        let start_y = search_box.bottom() + 28.0;

        for idx in 0..tile_count {
            let col = idx % cols;
            let row = idx / cols;
            let tx = start_x + (col as f32) * (tile_w + gap);
            let ty = start_y + (row as f32) * (tile_h + gap);
            if ty + tile_h <= canvas.bottom() - 8.0 {
                quick_link_tiles.push(ShellRect::new(tx, ty, tile_w, tile_h));
            }
        }
    }

    NtpLayoutGeometry {
        canvas,
        wordmark_rect,
        stats_pill,
        search_box,
        quick_link_tiles,
    }
}

/// D3D11 driver selection result for diagnostics and fallback tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum D3dDriverKind {
    Hardware,
    Warp,
    Stub,
}

/// Active GPU render target surface topology.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderTargetKind {
    DirectCompositionSwapChain,
    HwndSwapChain,
    OffscreenTexture,
    HeadlessStub,
}

/// Telemetry summary produced after rendering a single native shell frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderFrameStats {
    pub frame_index: u64,
    pub draw_ops: u32,
    pub active_tab_is_ntp: bool,
    pub driver_kind: D3dDriverKind,
    pub target_kind: RenderTargetKind,
    pub physical_width: u32,
    pub physical_height: u32,
}

/// Real Win32 DWM compositor backend applying Mica/Acrylic/Solid backdrop,
/// immersive dark mode, corner preference, and `DwmExtendFrameIntoClientArea`.
#[derive(Debug, Clone, Default)]
pub struct Win32DwmCompositor {
    pub last_policy: Option<DwmWindowPolicy>,
    pub last_margins: Option<(i32, i32, i32, i32)>,
    pub applied_count: u64,
    pub frame_count: u64,
    in_frame: bool,
}

impl Win32DwmCompositor {
    /// Creates a new [`Win32DwmCompositor`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies backdrop material (`Mica`, `Acrylic`, `MicaAlt`, `Solid`) via `DWMWA_SYSTEMBACKDROP_TYPE`.
    pub fn apply_backdrop(
        &self,
        hwnd_raw: isize,
        backdrop: BackdropMaterial,
    ) -> Result<(), NativeShellError> {
        win32_dwm::apply_backdrop(hwnd_raw, backdrop)
    }

    /// Applies Windows immersive dark mode attribute via `DWMWA_USE_IMMERSIVE_DARK_MODE`.
    pub fn apply_dark_mode(
        &self,
        hwnd_raw: isize,
        use_dark_mode: bool,
    ) -> Result<(), NativeShellError> {
        win32_dwm::apply_dark_mode(hwnd_raw, use_dark_mode)
    }

    /// Applies Windows 11 corner preference (`Rounded` or `Square`) via `DWMWA_WINDOW_CORNER_PREFERENCE`.
    pub fn apply_corner_style(
        &self,
        hwnd_raw: isize,
        corner_style: CornerStyle,
    ) -> Result<(), NativeShellError> {
        win32_dwm::apply_corner_style(hwnd_raw, corner_style)
    }

    /// Safely calls Win32 `DwmExtendFrameIntoClientArea` with explicit margins.
    pub fn extend_frame_into_client_area(
        &mut self,
        hwnd_raw: isize,
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    ) -> Result<(), NativeShellError> {
        win32_dwm::extend_frame(hwnd_raw, left, right, top, bottom)?;
        self.last_margins = Some((left, right, top, bottom));
        Ok(())
    }

    /// Extends the DWM frame across the entire client area (`MARGINS = -1`) for Mica + DirectComposition.
    pub fn extend_sheet_of_glass(&mut self, hwnd_raw: isize) -> Result<(), NativeShellError> {
        self.extend_frame_into_client_area(hwnd_raw, -1, -1, -1, -1)
    }

    /// Applies a complete [`DwmWindowPolicy`] and returns an explicit error on invalid `HWND` or Win32 failure.
    pub fn apply_policy_checked(
        &mut self,
        hwnd_raw: isize,
        policy: DwmWindowPolicy,
    ) -> Result<(), NativeShellError> {
        win32_dwm::apply_policy(hwnd_raw, policy)?;
        self.last_policy = Some(policy);
        self.applied_count += 1;
        Ok(())
    }
}

impl CompositorBackend for Win32DwmCompositor {
    fn apply_policy(&mut self, hwnd_raw: isize, policy: DwmWindowPolicy) {
        if hwnd_raw == 0 {
            return;
        }
        let _ = self.apply_policy_checked(hwnd_raw, policy);
    }

    fn begin_frame(&mut self) {
        self.in_frame = true;
    }

    fn end_frame(&mut self) {
        if self.in_frame {
            self.in_frame = false;
            self.frame_count += 1;
        }
    }
}

#[cfg(windows)]
mod win32_dwm {
    use super::NativeShellError;
    use crate::compositor::{BackdropMaterial, CornerStyle, DwmWindowPolicy};
    use core::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    #[inline]
    fn validate_hwnd(hwnd_raw: isize) -> Result<HWND, NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let valid = unsafe { IsWindow(Some(hwnd)).as_bool() };
        if !valid {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(hwnd)
    }

    pub fn apply_dark_mode(hwnd_raw: isize, use_dark_mode: bool) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let value: i32 = i32::from(use_dark_mode);
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&value).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| NativeShellError::Win32CallFailed {
                operation: "DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)",
                hresult: e.code().0,
            })
        }
    }

    pub fn apply_corner_style(
        hwnd_raw: isize,
        corner_style: CornerStyle,
    ) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let value: i32 = corner_style.to_dwm_value();
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&value).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|e| NativeShellError::Win32CallFailed {
                operation: "DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE)",
                hresult: e.code().0,
            })
        }
    }

    pub fn apply_backdrop(
        hwnd_raw: isize,
        backdrop: BackdropMaterial,
    ) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let value: i32 = backdrop.to_dwm_value();
        let res = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                std::ptr::from_ref(&value).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        if let Err(err) = res {
            // Windows 10 returns E_INVALIDARG (0x80070057) for DWMWA_SYSTEMBACKDROP_TYPE.
            const E_INVALIDARG: i32 = -2147024809_i32;
            if err.code().0 != E_INVALIDARG {
                return Err(NativeShellError::Win32CallFailed {
                    operation: "DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)",
                    hresult: err.code().0,
                });
            }
        }
        Ok(())
    }

    pub fn extend_frame(
        hwnd_raw: isize,
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    ) -> Result<(), NativeShellError> {
        let hwnd = validate_hwnd(hwnd_raw)?;
        let margins = MARGINS {
            cxLeftWidth: left,
            cxRightWidth: right,
            cyTopHeight: top,
            cyBottomHeight: bottom,
        };
        unsafe {
            DwmExtendFrameIntoClientArea(hwnd, &margins).map_err(|e| {
                NativeShellError::Win32CallFailed {
                    operation: "DwmExtendFrameIntoClientArea",
                    hresult: e.code().0,
                }
            })
        }
    }

    pub fn apply_policy(hwnd_raw: isize, policy: DwmWindowPolicy) -> Result<(), NativeShellError> {
        apply_dark_mode(hwnd_raw, policy.use_dark_mode)?;
        let _ = apply_corner_style(hwnd_raw, policy.corner_style);
        apply_backdrop(hwnd_raw, policy.backdrop)?;
        Ok(())
    }
}

#[cfg(not(windows))]
mod win32_dwm {
    use super::NativeShellError;
    use crate::compositor::{BackdropMaterial, CornerStyle, DwmWindowPolicy};

    pub fn apply_dark_mode(hwnd_raw: isize, _use_dark_mode: bool) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(())
    }

    pub fn apply_corner_style(
        hwnd_raw: isize,
        _corner_style: CornerStyle,
    ) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(())
    }

    pub fn apply_backdrop(
        hwnd_raw: isize,
        _backdrop: BackdropMaterial,
    ) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(())
    }

    pub fn extend_frame(
        hwnd_raw: isize,
        _left: i32,
        _right: i32,
        _top: i32,
        _bottom: i32,
    ) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(())
    }

    pub fn apply_policy(hwnd_raw: isize, _policy: DwmWindowPolicy) -> Result<(), NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Ok(())
    }
}

#[inline]
#[cfg(windows)]
fn rgba_to_d2d(c: Rgba8) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    let [r, g, b, a] = c.to_d2d_color_f();
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F { r, g, b, a }
}

#[inline]
#[cfg(windows)]
fn rgba_with_alpha(
    c: Rgba8,
    alpha_scale: f32,
) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    let [r, g, b, a] = c.to_d2d_color_f();
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        r,
        g,
        b,
        a: (a * alpha_scale).clamp(0.0, 1.0),
    }
}

#[inline]
#[cfg(windows)]
fn rect_to_d2d(r: ShellRect) -> windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
    windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

/// GPU-accelerated Direct2D + DirectWrite + D3D11 + DirectComposition shell renderer.
///
/// Supports both live `HWND`-bound DirectComposition swap chains and headless offscreen
/// `ID3D11Texture2D` targets (with automatic `HARDWARE` -> `WARP` fallback).
pub struct NativeD2dShellRenderer {
    inner: RendererImpl,
}

impl NativeD2dShellRenderer {
    /// Initializes a DirectComposition/DXGI-backed renderer bound to an existing Win32 `HWND`.
    pub fn new_for_hwnd(
        hwnd_raw: isize,
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<Self, NativeShellError> {
        RendererImpl::new_for_hwnd(hwnd_raw, width, height, dpi_scale).map(|inner| Self { inner })
    }

    /// Initializes a headless offscreen GPU renderer (D3D11 Hardware or WARP fallback + Direct2D + DirectWrite).
    ///
    /// Safe to construct and render in CI/headless environments without a visible window.
    pub fn new_offscreen(
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<Self, NativeShellError> {
        RendererImpl::new_offscreen(width, height, dpi_scale).map(|inner| Self { inner })
    }

    /// Resizes the backing swap chain or offscreen render target and updates Direct2D DPI scaling.
    pub fn resize(
        &mut self,
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<(), NativeShellError> {
        self.inner.resize(width, height, dpi_scale)
    }

    /// Renders a complete native chrome frame (titlebar/tabs, toolbar/omnibox, caption buttons,
    /// and zero-WebView2 native New Tab Page canvas when `state.active_tab_is_ntp` is true).
    pub fn render(
        &mut self,
        state: &NativeShellFrameState,
    ) -> Result<RenderFrameStats, NativeShellError> {
        self.inner.render(state)
    }

    /// Returns the current physical surface dimensions `(width, height)`.
    #[inline]
    pub fn viewport_size(&self) -> (u32, u32) {
        self.inner.viewport_size()
    }

    /// Returns the sanitized DPI scale factor (`0.5..=4.0`).
    #[inline]
    pub fn dpi_scale(&self) -> f32 {
        self.inner.dpi_scale()
    }

    /// Returns whether D3D11 initialized on hardware GPU or WARP software rasterizer.
    #[inline]
    pub fn driver_kind(&self) -> D3dDriverKind {
        self.inner.driver_kind()
    }

    /// Returns the active render target topology.
    #[inline]
    pub fn render_target_kind(&self) -> RenderTargetKind {
        self.inner.render_target_kind()
    }

    /// Returns `true` when DirectComposition visual hosting is active.
    #[inline]
    pub fn has_direct_composition(&self) -> bool {
        self.inner.has_direct_composition()
    }

    /// Returns the number of frames successfully rendered by this instance.
    #[inline]
    pub fn frame_count(&self) -> u64 {
        self.inner.frame_count()
    }
}

#[cfg(windows)]
struct CoreDevices {
    driver_kind: D3dDriverKind,
    d3d_device: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    d3d_context: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    d2d_factory: windows::Win32::Graphics::Direct2D::ID2D1Factory1,
    d2d_device: windows::Win32::Graphics::Direct2D::ID2D1Device,
    d2d_context: windows::Win32::Graphics::Direct2D::ID2D1DeviceContext,
    dwrite_factory: windows::Win32::Graphics::DirectWrite::IDWriteFactory,
}

#[cfg(windows)]
struct TextFormats {
    ui: windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    small: windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    title: windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    hero: windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
}

#[cfg(windows)]
struct RendererImpl {
    width: u32,
    height: u32,
    dpi_scale: f32,
    driver_kind: D3dDriverKind,
    target_kind: RenderTargetKind,
    frame_count: u64,
    _d3d_device: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    _d3d_context: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    _d2d_factory: windows::Win32::Graphics::Direct2D::ID2D1Factory1,
    _d2d_device: windows::Win32::Graphics::Direct2D::ID2D1Device,
    d2d_context: windows::Win32::Graphics::Direct2D::ID2D1DeviceContext,
    _dwrite_factory: windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    text_format_ui: windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    text_format_small: windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    text_format_title: windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    text_format_ntp_hero: windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    swap_chain: Option<windows::Win32::Graphics::Dxgi::IDXGISwapChain1>,
    dcomp_device: Option<windows::Win32::Graphics::DirectComposition::IDCompositionDevice>,
    _dcomp_target: Option<windows::Win32::Graphics::DirectComposition::IDCompositionTarget>,
    _dcomp_visual: Option<windows::Win32::Graphics::DirectComposition::IDCompositionVisual>,
    _offscreen_texture: Option<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>,
    target_bitmap: Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
}

#[cfg(windows)]
impl Drop for RendererImpl {
    fn drop(&mut self) {
        unsafe {
            // Detach target bitmap before releasing COM surfaces so D2D drops cleanly.
            self.d2d_context.SetTarget(None);
        }
        self.target_bitmap = None;
        self._offscreen_texture = None;
        self._dcomp_visual = None;
        self._dcomp_target = None;
        if let Some(dcomp) = self.dcomp_device.take() {
            let _ = unsafe { dcomp.Commit() };
        }
        self.swap_chain = None;
    }
}

#[cfg(windows)]
impl RendererImpl {
    fn sanitize_params(width: u32, height: u32, dpi_scale: f32) -> (u32, u32, f32) {
        let w = width.max(1);
        let h = height.max(1);
        let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        (w, h, scale)
    }

    fn create_core_devices() -> Result<CoreDevices, NativeShellError> {
        use windows::core::Interface;
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::Graphics::Direct2D::{
            D2D1CreateFactory, ID2D1Factory1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
            D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        };
        use windows::Win32::Graphics::Direct3D::{
            D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0,
            D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
        };
        use windows::Win32::Graphics::Direct3D11::{
            D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
        };
        use windows::Win32::Graphics::DirectWrite::{
            DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED,
        };
        use windows::Win32::Graphics::Dxgi::IDXGIDevice;

        let feature_levels = [
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];

        let mut d3d_device = None;
        let mut d3d_context = None;
        let mut driver_kind = D3dDriverKind::Hardware;

        let hw_res = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                Some(&mut d3d_context),
            )
        };

        if hw_res.is_err() || d3d_device.is_none() || d3d_context.is_none() {
            driver_kind = D3dDriverKind::Warp;
            d3d_device = None;
            d3d_context = None;
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    Some(&mut d3d_context),
                )
            }
            .map_err(|e| NativeShellError::Win32CallFailed {
                operation: "D3D11CreateDevice(WARP)",
                hresult: e.code().0,
            })?;
        }

        let d3d_device = d3d_device.ok_or(NativeShellError::Win32CallFailed {
            operation: "D3D11CreateDevice(device)",
            hresult: -1,
        })?;
        let d3d_context = d3d_context.ok_or(NativeShellError::Win32CallFailed {
            operation: "D3D11CreateDevice(context)",
            hresult: -1,
        })?;

        let dxgi_device: IDXGIDevice =
            d3d_device
                .cast()
                .map_err(|e| NativeShellError::Win32CallFailed {
                    operation: "ID3D11Device::cast::<IDXGIDevice>",
                    hresult: e.code().0,
                })?;

        let d2d_options = D2D1_FACTORY_OPTIONS::default();
        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&d2d_options)) }
                .map_err(|e| NativeShellError::Win32CallFailed {
                    operation: "D2D1CreateFactory",
                    hresult: e.code().0,
                })?;

        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device) }.map_err(|e| {
            NativeShellError::Win32CallFailed {
                operation: "ID2D1Factory1::CreateDevice",
                hresult: e.code().0,
            }
        })?;

        let d2d_context =
            unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) }.map_err(
                |e| NativeShellError::Win32CallFailed {
                    operation: "ID2D1Device::CreateDeviceContext",
                    hresult: e.code().0,
                },
            )?;

        let dwrite_factory: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
        }
        .map_err(|e| NativeShellError::Win32CallFailed {
            operation: "DWriteCreateFactory",
            hresult: e.code().0,
        })?;

        Ok(CoreDevices {
            driver_kind,
            d3d_device,
            d3d_context,
            d2d_factory,
            d2d_device,
            d2d_context,
            dwrite_factory,
        })
    }

    fn create_text_formats(
        dwrite: &windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    ) -> Result<TextFormats, NativeShellError> {
        use windows::core::w;
        use windows::Win32::Graphics::DirectWrite::{
            DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
        };

        let make_fmt = |size: f32,
                        weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
                        center_h: bool|
         -> Result<
            windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
            NativeShellError,
        > {
            let fmt = unsafe {
                dwrite.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
            }
            .map_err(|e| NativeShellError::Win32CallFailed {
                operation: "IDWriteFactory::CreateTextFormat",
                hresult: e.code().0,
            })?;
            unsafe {
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = fmt.SetTextAlignment(if center_h {
                    DWRITE_TEXT_ALIGNMENT_CENTER
                } else {
                    DWRITE_TEXT_ALIGNMENT_LEADING
                });
            }
            Ok(fmt)
        };

        let ui = make_fmt(13.0, DWRITE_FONT_WEIGHT_NORMAL, false)?;
        let small = make_fmt(11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, true)?;
        let title = make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?;
        let hero = make_fmt(32.0, DWRITE_FONT_WEIGHT_BOLD, true)?;
        Ok(TextFormats {
            ui,
            small,
            title,
            hero,
        })
    }

    fn new_offscreen(width: u32, height: u32, dpi_scale: f32) -> Result<Self, NativeShellError> {
        let (w, h, scale) = Self::sanitize_params(width, height, dpi_scale);
        let devices = Self::create_core_devices()?;
        let formats = Self::create_text_formats(&devices.dwrite_factory)?;

        let mut renderer = Self {
            width: w,
            height: h,
            dpi_scale: scale,
            driver_kind: devices.driver_kind,
            target_kind: RenderTargetKind::OffscreenTexture,
            frame_count: 0,
            _d3d_device: devices.d3d_device,
            _d3d_context: devices.d3d_context,
            _d2d_factory: devices.d2d_factory,
            _d2d_device: devices.d2d_device,
            d2d_context: devices.d2d_context,
            _dwrite_factory: devices.dwrite_factory,
            text_format_ui: formats.ui,
            text_format_small: formats.small,
            text_format_title: formats.title,
            text_format_ntp_hero: formats.hero,
            swap_chain: None,
            dcomp_device: None,
            _dcomp_target: None,
            _dcomp_visual: None,
            _offscreen_texture: None,
            target_bitmap: None,
        };
        renderer.bind_offscreen_target(w, h, scale)?;
        Ok(renderer)
    }

    fn new_for_hwnd(
        hwnd_raw: isize,
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<Self, NativeShellError> {
        use core::ffi::c_void;
        use windows::core::Interface;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::DirectComposition::DCompositionCreateDevice;
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_SAMPLE_DESC,
        };
        use windows::Win32::Graphics::Dxgi::{
            IDXGIDevice, IDXGIFactory2, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
            DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
        };
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;

        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
            return Err(NativeShellError::InvalidHwnd);
        }

        let (w, h, scale) = Self::sanitize_params(width, height, dpi_scale);
        let CoreDevices {
            driver_kind,
            d3d_device,
            d3d_context,
            d2d_factory,
            d2d_device,
            d2d_context,
            dwrite_factory,
        } = Self::create_core_devices()?;
        let TextFormats {
            ui: text_format_ui,
            small: text_format_small,
            title: text_format_title,
            hero: text_format_ntp_hero,
        } = Self::create_text_formats(&dwrite_factory)?;

        let dxgi_device: IDXGIDevice =
            d3d_device
                .cast()
                .map_err(|e| NativeShellError::Win32CallFailed {
                    operation: "ID3D11Device::cast::<IDXGIDevice>",
                    hresult: e.code().0,
                })?;
        let dxgi_adapter =
            unsafe { dxgi_device.GetAdapter() }.map_err(|e| NativeShellError::Win32CallFailed {
                operation: "IDXGIDevice::GetAdapter",
                hresult: e.code().0,
            })?;
        let dxgi_factory: IDXGIFactory2 =
            unsafe { dxgi_adapter.GetParent() }.map_err(|e| NativeShellError::Win32CallFailed {
                operation: "IDXGIAdapter::GetParent::<IDXGIFactory2>",
                hresult: e.code().0,
            })?;

        let mut target_kind = RenderTargetKind::DirectCompositionSwapChain;
        let mut dcomp_device = None;
        let mut dcomp_target = None;
        let mut dcomp_visual = None;
        let mut swap_chain = None;

        // Try DirectComposition visual tree first (zero GDI cutouts, Mica-compatible premultiplied alpha).
        let dcomp_res: windows::core::Result<
            windows::Win32::Graphics::DirectComposition::IDCompositionDevice,
        > = unsafe { DCompositionCreateDevice(&dxgi_device) };
        if let Ok(dcomp) = dcomp_res {
            let comp_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };

            if let (Ok(sc), Ok(tgt), Ok(vis)) = (
                unsafe {
                    dxgi_factory.CreateSwapChainForComposition(&d3d_device, &comp_desc, None)
                },
                unsafe { dcomp.CreateTargetForHwnd(hwnd, true) },
                unsafe { dcomp.CreateVisual() },
            ) {
                if unsafe { vis.SetContent(&sc) }.is_ok()
                    && unsafe { tgt.SetRoot(&vis) }.is_ok()
                    && unsafe { dcomp.Commit() }.is_ok()
                {
                    swap_chain = Some(sc);
                    dcomp_device = Some(dcomp);
                    dcomp_target = Some(tgt);
                    dcomp_visual = Some(vis);
                }
            }
        }

        // Fallback to HWND swap chain if DirectComposition is unavailable on the host session.
        if swap_chain.is_none() {
            target_kind = RenderTargetKind::HwndSwapChain;
            let hwnd_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: 0,
            };
            if let Ok(sc) = unsafe {
                dxgi_factory.CreateSwapChainForHwnd(&d3d_device, hwnd, &hwnd_desc, None, None)
            } {
                swap_chain = Some(sc);
            }
        }

        // Final safety net for non-interactive/service sessions: offscreen GPU texture.
        if swap_chain.is_none() {
            target_kind = RenderTargetKind::OffscreenTexture;
        }

        let mut renderer = Self {
            width: w,
            height: h,
            dpi_scale: scale,
            driver_kind,
            target_kind,
            frame_count: 0,
            _d3d_device: d3d_device,
            _d3d_context: d3d_context,
            _d2d_factory: d2d_factory,
            _d2d_device: d2d_device,
            d2d_context,
            _dwrite_factory: dwrite_factory,
            text_format_ui,
            text_format_small,
            text_format_title,
            text_format_ntp_hero,
            swap_chain,
            dcomp_device,
            _dcomp_target: dcomp_target,
            _dcomp_visual: dcomp_visual,
            _offscreen_texture: None,
            target_bitmap: None,
        };

        if renderer.swap_chain.is_some() {
            renderer.bind_swapchain_target(scale)?;
        } else {
            renderer.bind_offscreen_target(w, h, scale)?;
        }

        Ok(renderer)
    }

    fn bind_swapchain_target(&mut self, dpi_scale: f32) -> Result<(), NativeShellError> {
        use windows::Win32::Graphics::Direct2D::Common::{
            D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
        };
        use windows::Win32::Graphics::Direct2D::{
            D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
        };
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
        use windows::Win32::Graphics::Dxgi::IDXGISurface;

        let sc = self
            .swap_chain
            .as_ref()
            .ok_or(NativeShellError::InvalidViewport)?;
        let surface: IDXGISurface =
            unsafe { sc.GetBuffer(0) }.map_err(|e| NativeShellError::Win32CallFailed {
                operation: "IDXGISwapChain1::GetBuffer(0)",
                hresult: e.code().0,
            })?;

        let alpha_mode = if self.target_kind == RenderTargetKind::DirectCompositionSwapChain {
            D2D1_ALPHA_MODE_PREMULTIPLIED
        } else {
            D2D1_ALPHA_MODE_IGNORE
        };
        let dpi = 96.0 * dpi_scale;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: alpha_mode,
            },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };

        let bitmap = unsafe {
            self.d2d_context
                .CreateBitmapFromDxgiSurface(&surface, Some(&props))
        }
        .map_err(|e| NativeShellError::Win32CallFailed {
            operation: "ID2D1DeviceContext::CreateBitmapFromDxgiSurface(SwapChain)",
            hresult: e.code().0,
        })?;

        unsafe {
            self.d2d_context.SetTarget(&bitmap);
            self.d2d_context.SetDpi(dpi, dpi);
        }
        self.target_bitmap = Some(bitmap);
        Ok(())
    }

    fn bind_offscreen_target(
        &mut self,
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<(), NativeShellError> {
        use windows::core::Interface;
        use windows::Win32::Graphics::Direct2D::Common::{
            D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
        };
        use windows::Win32::Graphics::Direct2D::{
            D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
        };
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC,
            D3D11_USAGE_DEFAULT,
        };
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
        };
        use windows::Win32::Graphics::Dxgi::IDXGISurface;

        let tex_desc = D3D11_TEXTURE2D_DESC {
            Width: width.max(1),
            Height: height.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };

        let mut texture = None;
        unsafe {
            self._d3d_device
                .CreateTexture2D(&tex_desc, None, Some(&mut texture))
        }
        .map_err(|e| NativeShellError::Win32CallFailed {
            operation: "ID3D11Device::CreateTexture2D",
            hresult: e.code().0,
        })?;

        let texture = texture.ok_or(NativeShellError::Win32CallFailed {
            operation: "ID3D11Device::CreateTexture2D(None)",
            hresult: -1,
        })?;
        let surface: IDXGISurface =
            texture
                .cast()
                .map_err(|e| NativeShellError::Win32CallFailed {
                    operation: "ID3D11Texture2D::cast::<IDXGISurface>",
                    hresult: e.code().0,
                })?;

        let dpi = 96.0 * dpi_scale;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };

        let bitmap = unsafe {
            self.d2d_context
                .CreateBitmapFromDxgiSurface(&surface, Some(&props))
        }
        .map_err(|e| NativeShellError::Win32CallFailed {
            operation: "ID2D1DeviceContext::CreateBitmapFromDxgiSurface(Offscreen)",
            hresult: e.code().0,
        })?;

        unsafe {
            self.d2d_context.SetTarget(&bitmap);
            self.d2d_context.SetDpi(dpi, dpi);
        }
        self._offscreen_texture = Some(texture);
        self.target_bitmap = Some(bitmap);
        Ok(())
    }

    fn resize(&mut self, width: u32, height: u32, dpi_scale: f32) -> Result<(), NativeShellError> {
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
        use windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG;

        let (w, h, scale) = Self::sanitize_params(width, height, dpi_scale);
        if self.width == w && self.height == h && (self.dpi_scale - scale).abs() < 0.001 {
            return Ok(());
        }

        // Must release all D2D references to the backbuffer before ResizeBuffers.
        unsafe {
            self.d2d_context.SetTarget(None);
        }
        self.target_bitmap = None;
        self._offscreen_texture = None;

        self.width = w;
        self.height = h;
        self.dpi_scale = scale;

        if let Some(sc) = &self.swap_chain {
            unsafe { sc.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)) }
                .map_err(|e| NativeShellError::Win32CallFailed {
                    operation: "IDXGISwapChain1::ResizeBuffers",
                    hresult: e.code().0,
                })?;
            self.bind_swapchain_target(scale)?;
            if let Some(dcomp) = &self.dcomp_device {
                let _ = unsafe { dcomp.Commit() };
            }
        } else {
            self.bind_offscreen_target(w, h, scale)?;
        }

        Ok(())
    }

    fn render(
        &mut self,
        state: &NativeShellFrameState,
    ) -> Result<RenderFrameStats, NativeShellError> {
        use windows::Win32::Graphics::Direct2D::Common::{
            D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_POINT_2F,
        };
        use windows::Win32::Graphics::Direct2D::{D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ROUNDED_RECT};
        use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
        use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;

        let layout = state.solve_layout();
        let tokens = &state.theme;
        let mut draw_ops = 0u32;

        let make_brush = |color: D2D1_COLOR_F| -> Result<
            windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
            NativeShellError,
        > {
            unsafe { self.d2d_context.CreateSolidColorBrush(&color, None) }.map_err(|e| {
                NativeShellError::Win32CallFailed {
                    operation: "ID2D1DeviceContext::CreateSolidColorBrush",
                    hresult: e.code().0,
                }
            })
        };

        let bg_brush = make_brush(rgba_to_d2d(tokens.bg))?;
        let surface_brush = make_brush(rgba_to_d2d(tokens.surface))?;
        let input_brush = make_brush(rgba_to_d2d(tokens.input))?;
        let elevated_brush = make_brush(rgba_to_d2d(tokens.elevated))?;
        let hover_brush = make_brush(rgba_to_d2d(tokens.hover))?;
        let text_brush = make_brush(rgba_to_d2d(tokens.text))?;
        let text_muted_brush = make_brush(rgba_to_d2d(tokens.text_muted))?;
        let border_brush = make_brush(rgba_to_d2d(tokens.border))?;
        let border_strong_brush = make_brush(rgba_to_d2d(tokens.border_strong))?;
        let accent_brush = make_brush(rgba_to_d2d(if state.is_private {
            tokens.private_accent
        } else {
            tokens.accent
        }))?;
        let success_brush = make_brush(rgba_to_d2d(tokens.success_fg))?;
        let close_hover_brush = make_brush(rgba_to_d2d(Rgba8::rgb(0xC4, 0x2B, 0x1C)))?;
        let close_hover_glyph_brush = make_brush(rgba_to_d2d(Rgba8::rgb(0xFF, 0xFF, 0xFF)))?;
        let glow_brush = make_brush(rgba_with_alpha(
            if state.is_private {
                tokens.private_accent
            } else {
                tokens.accent
            },
            0.14,
        ))?;

        let draw_text =
            |text: &str,
             fmt: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
             rect: ShellRect,
             brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush| {
                if rect.is_empty() || text.is_empty() {
                    return;
                }
                let wide: Vec<u16> = text.encode_utf16().collect();
                unsafe {
                    self.d2d_context.DrawText(
                        &wide,
                        fmt,
                        &rect_to_d2d(rect),
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            };

        unsafe {
            self.d2d_context.BeginDraw();
            let clear_color = if self.target_kind == RenderTargetKind::DirectCompositionSwapChain
                && tokens.backdrop_blur
                && !state.active_tab_is_ntp
            {
                // Transparent over DWM Mica for chrome strip while keeping surface pills crisp.
                D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }
            } else {
                rgba_to_d2d(tokens.bg)
            };
            self.d2d_context.Clear(Some(&clear_color));
        }
        draw_ops += 1;

        // 1. Caption bar + optional Classic toolbar + vertical rail background
        if !layout.caption_rect.is_empty() {
            let caption_bg = if tokens.backdrop_blur
                && self.target_kind == RenderTargetKind::DirectCompositionSwapChain
            {
                make_brush(rgba_with_alpha(tokens.bg, tokens.glass_opacity))?
            } else {
                bg_brush.clone()
            };
            unsafe {
                self.d2d_context
                    .FillRectangle(&rect_to_d2d(layout.caption_rect), &caption_bg);
            }
            draw_ops += 1;
        }
        if let Some(toolbar) = layout.toolbar_rect {
            unsafe {
                self.d2d_context
                    .FillRectangle(&rect_to_d2d(toolbar), &surface_brush);
            }
            draw_ops += 1;
        }
        if let Some(rail) = layout.vertical_rail_rect {
            unsafe {
                self.d2d_context
                    .FillRectangle(&rect_to_d2d(rail), &surface_brush);
                self.d2d_context.DrawLine(
                    D2D_POINT_2F {
                        x: rail.right(),
                        y: rail.y,
                    },
                    D2D_POINT_2F {
                        x: rail.right(),
                        y: rail.bottom(),
                    },
                    &border_brush,
                    tokens.border_width_px,
                    None,
                );
            }
            draw_ops += 2;
        }

        // 2. Tabs (rounded pill geometry matching ShellLayout.tab_rects)
        for (idx, tab_rect) in layout.tab_rects.iter().enumerate() {
            if let Some(tab) = state.tabs.get(idx) {
                let is_hovered = state.hover_target
                    == Some(HitTestResult::ClientInteractive(InteractiveKind::Tab(idx)));
                let fill = if tab.is_active {
                    &elevated_brush
                } else if is_hovered {
                    &hover_brush
                } else {
                    &surface_brush
                };
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect_to_d2d(*tab_rect),
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                unsafe {
                    self.d2d_context.FillRoundedRectangle(&rr, fill);
                    let stroke = if tab.is_active {
                        &border_strong_brush
                    } else {
                        &border_brush
                    };
                    self.d2d_context.DrawRoundedRectangle(
                        &rr,
                        stroke,
                        tokens.border_width_px,
                        None,
                    );
                }
                draw_ops += 2;

                if tab.is_private {
                    let dot = D2D1_ROUNDED_RECT {
                        rect: rect_to_d2d(ShellRect::new(
                            tab_rect.x + 8.0,
                            tab_rect.y + (tab_rect.height - 6.0) * 0.5,
                            6.0,
                            6.0,
                        )),
                        radiusX: 3.0,
                        radiusY: 3.0,
                    };
                    unsafe {
                        self.d2d_context.FillRoundedRectangle(&dot, &accent_brush);
                    }
                    draw_ops += 1;
                }

                let text_left = tab_rect.x + if tab.is_private { 18.0 } else { 10.0 };
                let close_rect = tab_close_button_rect(*tab_rect, tab.is_pinned);
                let text_right = close_rect
                    .map(|c| c.x - 4.0)
                    .unwrap_or_else(|| tab_rect.right() - 6.0);
                if text_right > text_left + 4.0 {
                    let label_rect = ShellRect::new(
                        text_left,
                        tab_rect.y,
                        text_right - text_left,
                        tab_rect.height,
                    );
                    let label = if tab.is_pinned {
                        tab.title.chars().take(2).collect::<String>()
                    } else {
                        tab.title.clone()
                    };
                    draw_text(
                        &label,
                        &self.text_format_title,
                        label_rect,
                        if tab.is_active {
                            &text_brush
                        } else {
                            &text_muted_brush
                        },
                    );
                    draw_ops += 1;
                }

                if let Some(cr) = close_rect {
                    if state.hovered_tab_close_index == Some(idx) {
                        let hover_rr = D2D1_ROUNDED_RECT {
                            rect: rect_to_d2d(cr),
                            radiusX: 4.0,
                            radiusY: 4.0,
                        };
                        unsafe {
                            self.d2d_context
                                .FillRoundedRectangle(&hover_rr, &hover_brush);
                        }
                        draw_ops += 1;
                    }
                    let pad = 4.5;
                    unsafe {
                        self.d2d_context.DrawLine(
                            D2D_POINT_2F {
                                x: cr.x + pad,
                                y: cr.y + pad,
                            },
                            D2D_POINT_2F {
                                x: cr.right() - pad,
                                y: cr.bottom() - pad,
                            },
                            &text_muted_brush,
                            1.25,
                            None,
                        );
                        self.d2d_context.DrawLine(
                            D2D_POINT_2F {
                                x: cr.right() - pad,
                                y: cr.y + pad,
                            },
                            D2D_POINT_2F {
                                x: cr.x + pad,
                                y: cr.bottom() - pad,
                            },
                            &text_muted_brush,
                            1.25,
                            None,
                        );
                    }
                    draw_ops += 2;
                }
            }
        }

        // 3. New Tab (+) button
        if let Some(btn) = layout.new_tab_button_rect {
            let is_hovered = state.hover_target
                == Some(HitTestResult::ClientInteractive(
                    InteractiveKind::NewTabButton,
                ));
            if is_hovered {
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect_to_d2d(btn),
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                unsafe {
                    self.d2d_context.FillRoundedRectangle(&rr, &hover_brush);
                }
                draw_ops += 1;
            }
            let cx = btn.x + btn.width * 0.5;
            let cy = btn.y + btn.height * 0.5;
            let arm = 5.0;
            unsafe {
                self.d2d_context.DrawLine(
                    D2D_POINT_2F { x: cx - arm, y: cy },
                    D2D_POINT_2F { x: cx + arm, y: cy },
                    &text_brush,
                    1.5,
                    None,
                );
                self.d2d_context.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy - arm },
                    D2D_POINT_2F { x: cx, y: cy + arm },
                    &text_brush,
                    1.5,
                    None,
                );
            }
            draw_ops += 2;
        }

        // 4. Navigation Cluster (Back, Forward, Reload vectors)
        if let Some(nav_rect) = find_region_rect(&layout, InteractiveKind::NavigationCluster) {
            let [back, forward, reload] = nav_button_rects(nav_rect);
            let draw_chevron = |r: ShellRect, dir: f32, enabled: bool| {
                let cx = r.x + r.width * 0.5;
                let cy = r.y + r.height * 0.5;
                let b = if enabled {
                    &text_brush
                } else {
                    &text_muted_brush
                };
                unsafe {
                    self.d2d_context.DrawLine(
                        D2D_POINT_2F {
                            x: cx + 2.5 * dir,
                            y: cy - 4.5,
                        },
                        D2D_POINT_2F {
                            x: cx - 2.5 * dir,
                            y: cy,
                        },
                        b,
                        1.5,
                        None,
                    );
                    self.d2d_context.DrawLine(
                        D2D_POINT_2F {
                            x: cx - 2.5 * dir,
                            y: cy,
                        },
                        D2D_POINT_2F {
                            x: cx + 2.5 * dir,
                            y: cy + 4.5,
                        },
                        b,
                        1.5,
                        None,
                    );
                }
            };
            draw_chevron(back, 1.0, state.can_go_back);
            draw_chevron(forward, -1.0, state.can_go_forward);

            // Reload circular arc via ID2D1PathGeometry
            if let Ok(path) = unsafe { self._d2d_factory.CreatePathGeometry() } {
                if let Ok(sink) = unsafe { path.Open() } {
                    let cx = reload.x + reload.width * 0.5;
                    let cy = reload.y + reload.height * 0.5;
                    let r = 5.0_f32;
                    unsafe {
                        sink.BeginFigure(
                            D2D_POINT_2F { x: cx + r, y: cy },
                            D2D1_FIGURE_BEGIN_HOLLOW,
                        );
                        sink.AddLine(D2D_POINT_2F { x: cx, y: cy + r });
                        sink.AddLine(D2D_POINT_2F { x: cx - r, y: cy });
                        sink.AddLine(D2D_POINT_2F { x: cx, y: cy - r });
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        let _ = sink.Close();
                        self.d2d_context.DrawGeometry(&path, &text_brush, 1.4, None);
                    }
                    draw_ops += 1;
                }
            }
            draw_ops += 4;
        }

        // 5. Pill Omnibox + Security Badge + Live Text + Caret
        if !layout.omnibox_rect.is_empty() {
            let omni = layout.omnibox_rect;
            let omni_rr = D2D1_ROUNDED_RECT {
                rect: rect_to_d2d(omni),
                radiusX: omni.height * 0.5,
                radiusY: omni.height * 0.5,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&omni_rr, &input_brush);
                let stroke = if state.omnibox_focused {
                    &accent_brush
                } else {
                    &border_brush
                };
                self.d2d_context.DrawRoundedRectangle(
                    &omni_rr,
                    stroke,
                    if state.omnibox_focused {
                        1.75
                    } else {
                        tokens.border_width_px
                    },
                    None,
                );
            }
            draw_ops += 2;

            let mut cursor_x = omni.x + 8.0;
            // HTTPS / Internal lock badge
            let badge_w = 20.0_f32;
            if omni.width >= 120.0 {
                let badge_rect =
                    ShellRect::new(cursor_x, omni.y + (omni.height - 18.0) * 0.5, badge_w, 18.0);
                let lock_label = if state.security.is_internal {
                    "AE"
                } else if state.security.is_https {
                    "TLS"
                } else {
                    "!"
                };
                draw_text(
                    lock_label,
                    &self.text_format_small,
                    badge_rect,
                    if state.security.is_https {
                        &success_brush
                    } else {
                        &accent_brush
                    },
                );
                cursor_x = badge_rect.right() + 4.0;
                draw_ops += 1;
            }

            // Shield + Tunnel chip on right side of Omnibox when wide enough
            let mut right_limit = omni.right() - 10.0;
            if omni.width >= 240.0 {
                let chip_label = format!(
                    "S:{} {}",
                    state.security.shield_blocked_count,
                    state.security.tunnel_status.badge_label()
                );
                let chip_w = 78.0_f32;
                let chip_rect = ShellRect::new(
                    (right_limit - chip_w).max(cursor_x + 20.0),
                    omni.y + (omni.height - 20.0) * 0.5,
                    chip_w,
                    20.0,
                );
                let chip_rr = D2D1_ROUNDED_RECT {
                    rect: rect_to_d2d(chip_rect),
                    radiusX: 10.0,
                    radiusY: 10.0,
                };
                unsafe {
                    self.d2d_context
                        .FillRoundedRectangle(&chip_rr, &elevated_brush);
                }
                draw_text(
                    &chip_label,
                    &self.text_format_small,
                    chip_rect,
                    &text_muted_brush,
                );
                right_limit = chip_rect.x - 6.0;
                draw_ops += 2;
            }

            let text_w = (right_limit - cursor_x).max(0.0);
            if text_w > 8.0 {
                let text_rect = ShellRect::new(cursor_x, omni.y, text_w, omni.height);
                let display_text = if !state.omnibox_text.is_empty() {
                    state.omnibox_text.as_str()
                } else if state.omnibox_focused {
                    ""
                } else {
                    "Search or enter URL"
                };
                let display_brush = if state.omnibox_text.is_empty() && !state.omnibox_focused {
                    &text_muted_brush
                } else {
                    &text_brush
                };
                draw_text(display_text, &self.text_format_ui, text_rect, display_brush);
                draw_ops += 1;

                if state.omnibox_focused {
                    let caret_x = self.measure_caret_x(
                        &state.omnibox_text,
                        state.omnibox_caret_pos,
                        text_w,
                        omni.height,
                    );
                    let cx = (cursor_x + caret_x).min(right_limit - 1.0);
                    unsafe {
                        self.d2d_context.DrawLine(
                            D2D_POINT_2F {
                                x: cx,
                                y: omni.y + 6.0,
                            },
                            D2D_POINT_2F {
                                x: cx,
                                y: omni.bottom() - 6.0,
                            },
                            &accent_brush,
                            1.5,
                            None,
                        );
                    }
                    draw_ops += 1;
                }
            }
        }

        // 6. Action Pill (Shield / Vault / Sidebar / Settings)
        if let Some(action_rect) = find_region_rect(&layout, InteractiveKind::ActionPill) {
            let pill_rr = D2D1_ROUNDED_RECT {
                rect: rect_to_d2d(action_rect),
                radiusX: 8.0,
                radiusY: 8.0,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&pill_rr, &surface_brush);
            }
            let buttons = action_button_rects(action_rect);
            let labels = ["SH", "VT", "SB", "ST"];
            for (rect, label) in buttons.iter().zip(labels.iter()) {
                if rect.width >= 10.0 {
                    draw_text(label, &self.text_format_small, *rect, &text_muted_brush);
                    draw_ops += 1;
                }
            }
            draw_ops += 1;
        }

        // 7. Win32 Caption Window Controls (_, [], X)
        for (rect, hit_kind, is_close) in [
            (
                layout.window_controls.minimize,
                HitTestResult::MinimizeButton,
                false,
            ),
            (
                layout.window_controls.maximize,
                HitTestResult::MaximizeButton,
                false,
            ),
            (
                layout.window_controls.close,
                HitTestResult::CloseButton,
                true,
            ),
        ] {
            if rect.is_empty() {
                continue;
            }
            if state.hover_target == Some(hit_kind) {
                let fill = if is_close {
                    &close_hover_brush
                } else {
                    &hover_brush
                };
                unsafe {
                    self.d2d_context.FillRectangle(&rect_to_d2d(rect), fill);
                }
                draw_ops += 1;
            }
            let cx = rect.x + rect.width * 0.5;
            let cy = rect.y + rect.height * 0.5;
            let glyph_brush = if is_close && state.hover_target == Some(hit_kind) {
                &close_hover_glyph_brush
            } else {
                &text_brush
            };
            match hit_kind {
                HitTestResult::MinimizeButton => unsafe {
                    self.d2d_context.DrawLine(
                        D2D_POINT_2F { x: cx - 5.0, y: cy },
                        D2D_POINT_2F { x: cx + 5.0, y: cy },
                        glyph_brush,
                        1.25,
                        None,
                    );
                },
                HitTestResult::MaximizeButton => unsafe {
                    let box_r = rect_to_d2d(ShellRect::new(cx - 4.5, cy - 4.5, 9.0, 9.0));
                    self.d2d_context
                        .DrawRectangle(&box_r, glyph_brush, 1.25, None);
                },
                HitTestResult::CloseButton => unsafe {
                    self.d2d_context.DrawLine(
                        D2D_POINT_2F {
                            x: cx - 4.5,
                            y: cy - 4.5,
                        },
                        D2D_POINT_2F {
                            x: cx + 4.5,
                            y: cy + 4.5,
                        },
                        glyph_brush,
                        1.25,
                        None,
                    );
                    self.d2d_context.DrawLine(
                        D2D_POINT_2F {
                            x: cx + 4.5,
                            y: cy - 4.5,
                        },
                        D2D_POINT_2F {
                            x: cx - 4.5,
                            y: cy + 4.5,
                        },
                        glyph_brush,
                        1.25,
                        None,
                    );
                },
                _ => {}
            }
            draw_ops += 1;
        }

        // 8. Zero-WebView2 Native Direct2D / DirectWrite New Tab Page Canvas
        if state.active_tab_is_ntp {
            let ntp = compute_ntp_geometry(&layout, state.quick_links.len());
            if !ntp.canvas.is_empty() {
                unsafe {
                    self.d2d_context
                        .FillRectangle(&rect_to_d2d(ntp.canvas), &bg_brush);
                }
                draw_ops += 1;

                if !tokens.high_contrast && !tokens.eco_reduced_motion {
                    let halo = D2D1_ROUNDED_RECT {
                        rect: rect_to_d2d(ShellRect::new(
                            ntp.wordmark_rect.x - 40.0,
                            ntp.wordmark_rect.y - 24.0,
                            ntp.wordmark_rect.width + 80.0,
                            110.0,
                        )),
                        radiusX: 55.0,
                        radiusY: 55.0,
                    };
                    unsafe {
                        self.d2d_context.FillRoundedRectangle(&halo, &glow_brush);
                    }
                    draw_ops += 1;
                }

                let wordmark = if state.is_private {
                    "AETHER PRIVATE"
                } else {
                    "AETHER"
                };
                draw_text(
                    wordmark,
                    &self.text_format_ntp_hero,
                    ntp.wordmark_rect,
                    &text_brush,
                );
                draw_ops += 1;

                if !ntp.stats_pill.is_empty() {
                    let stats_rr = D2D1_ROUNDED_RECT {
                        rect: rect_to_d2d(ntp.stats_pill),
                        radiusX: 15.0,
                        radiusY: 15.0,
                    };
                    unsafe {
                        self.d2d_context
                            .FillRoundedRectangle(&stats_rr, &surface_brush);
                        self.d2d_context.DrawRoundedRectangle(
                            &stats_rr,
                            &border_brush,
                            tokens.border_width_px,
                            None,
                        );
                    }
                    let stats_label = format!(
                        "Shield: {} blocked  |  Trackers: {}  |  Tunnel: {}",
                        state.security.shield_blocked_count,
                        state.security.trackers_blocked_total,
                        state.security.tunnel_status.badge_label()
                    );
                    draw_text(
                        &stats_label,
                        &self.text_format_small,
                        ntp.stats_pill,
                        &text_muted_brush,
                    );
                    draw_ops += 3;
                }

                if !ntp.search_box.is_empty() {
                    let search_rr = D2D1_ROUNDED_RECT {
                        rect: rect_to_d2d(ntp.search_box),
                        radiusX: 23.0,
                        radiusY: 23.0,
                    };
                    unsafe {
                        self.d2d_context
                            .FillRoundedRectangle(&search_rr, &input_brush);
                        let stroke = if state.ntp_search_focused {
                            &accent_brush
                        } else {
                            &border_strong_brush
                        };
                        self.d2d_context.DrawRoundedRectangle(
                            &search_rr,
                            stroke,
                            if state.ntp_search_focused {
                                1.75
                            } else {
                                tokens.border_width_px
                            },
                            None,
                        );
                    }
                    let search_inner = ShellRect::new(
                        ntp.search_box.x + 18.0,
                        ntp.search_box.y,
                        (ntp.search_box.width - 36.0).max(0.0),
                        ntp.search_box.height,
                    );
                    let (search_str, search_brush) = if state.ntp_search_text.is_empty() {
                        ("Search the web or enter address...", &text_muted_brush)
                    } else {
                        (state.ntp_search_text.as_str(), &text_brush)
                    };
                    draw_text(search_str, &self.text_format_ui, search_inner, search_brush);
                    draw_ops += 3;
                }

                for (idx, tile) in ntp.quick_link_tiles.iter().enumerate() {
                    if let Some(link) = state.quick_links.get(idx) {
                        let tile_rr = D2D1_ROUNDED_RECT {
                            rect: rect_to_d2d(*tile),
                            radiusX: 12.0,
                            radiusY: 12.0,
                        };
                        unsafe {
                            self.d2d_context
                                .FillRoundedRectangle(&tile_rr, &surface_brush);
                            self.d2d_context.DrawRoundedRectangle(
                                &tile_rr,
                                &border_brush,
                                tokens.border_width_px,
                                None,
                            );
                        }
                        let icon_rect = ShellRect::new(
                            tile.x + (tile.width - 32.0) * 0.5,
                            tile.y + 14.0,
                            32.0,
                            32.0,
                        );
                        let icon_rr = D2D1_ROUNDED_RECT {
                            rect: rect_to_d2d(icon_rect),
                            radiusX: 16.0,
                            radiusY: 16.0,
                        };
                        unsafe {
                            self.d2d_context
                                .FillRoundedRectangle(&icon_rr, &elevated_brush);
                        }
                        draw_text(
                            &link.icon_label,
                            &self.text_format_small,
                            icon_rect,
                            &accent_brush,
                        );
                        let title_rect = ShellRect::new(
                            tile.x + 6.0,
                            icon_rect.bottom() + 6.0,
                            (tile.width - 12.0).max(0.0),
                            22.0,
                        );
                        draw_text(
                            &link.title,
                            &self.text_format_small,
                            title_rect,
                            &text_brush,
                        );
                        draw_ops += 5;
                    }
                }
            }
        }

        unsafe { self.d2d_context.EndDraw(None, None) }.map_err(|e| {
            NativeShellError::Win32CallFailed {
                operation: "ID2D1DeviceContext::EndDraw",
                hresult: e.code().0,
            }
        })?;

        if let Some(sc) = &self.swap_chain {
            unsafe { sc.Present(0, DXGI_PRESENT(0)) }
                .ok()
                .map_err(|e| NativeShellError::Win32CallFailed {
                    operation: "IDXGISwapChain1::Present",
                    hresult: e.code().0,
                })?;
        }
        if let Some(dcomp) = &self.dcomp_device {
            unsafe { dcomp.Commit() }.map_err(|e| NativeShellError::Win32CallFailed {
                operation: "IDCompositionDevice::Commit",
                hresult: e.code().0,
            })?;
        }

        self.frame_count += 1;
        Ok(RenderFrameStats {
            frame_index: self.frame_count,
            draw_ops,
            active_tab_is_ntp: state.active_tab_is_ntp,
            driver_kind: self.driver_kind,
            target_kind: self.target_kind,
            physical_width: self.width,
            physical_height: self.height,
        })
    }

    fn measure_caret_x(
        &self,
        text: &str,
        caret_chars: usize,
        max_width: f32,
        max_height: f32,
    ) -> f32 {
        use windows::Win32::Graphics::DirectWrite::DWRITE_HIT_TEST_METRICS;

        if text.is_empty() || caret_chars == 0 {
            return 0.0;
        }
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let clamped_utf16_pos = text
            .chars()
            .take(caret_chars)
            .map(|ch| ch.len_utf16())
            .sum::<usize>()
            .min(utf16.len()) as u32;

        let Ok(layout) = (unsafe {
            self._dwrite_factory.CreateTextLayout(
                &utf16,
                &self.text_format_ui,
                max_width,
                max_height,
            )
        }) else {
            return (caret_chars as f32 * 7.2).min(max_width);
        };

        let mut x = 0.0_f32;
        let mut y = 0.0_f32;
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        if unsafe {
            layout.HitTestTextPosition(clamped_utf16_pos, false, &mut x, &mut y, &mut metrics)
        }
        .is_ok()
        {
            x.max(0.0).min(max_width)
        } else {
            (caret_chars as f32 * 7.2).min(max_width)
        }
    }

    #[inline]
    fn viewport_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    #[inline]
    fn dpi_scale(&self) -> f32 {
        self.dpi_scale
    }

    #[inline]
    fn driver_kind(&self) -> D3dDriverKind {
        self.driver_kind
    }

    #[inline]
    fn render_target_kind(&self) -> RenderTargetKind {
        self.target_kind
    }

    #[inline]
    fn has_direct_composition(&self) -> bool {
        self.dcomp_device.is_some()
    }

    #[inline]
    fn frame_count(&self) -> u64 {
        self.frame_count
    }
}

#[cfg(not(windows))]
struct RendererImpl {
    width: u32,
    height: u32,
    dpi_scale: f32,
    frame_count: u64,
}

#[cfg(not(windows))]
impl RendererImpl {
    fn new_for_hwnd(
        hwnd_raw: isize,
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<Self, NativeShellError> {
        if hwnd_raw == 0 {
            return Err(NativeShellError::InvalidHwnd);
        }
        Self::new_offscreen(width, height, dpi_scale)
    }

    fn new_offscreen(width: u32, height: u32, dpi_scale: f32) -> Result<Self, NativeShellError> {
        let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        Ok(Self {
            width: width.max(1),
            height: height.max(1),
            dpi_scale: scale,
            frame_count: 0,
        })
    }

    fn resize(&mut self, width: u32, height: u32, dpi_scale: f32) -> Result<(), NativeShellError> {
        self.width = width.max(1);
        self.height = height.max(1);
        self.dpi_scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        Ok(())
    }

    fn render(
        &mut self,
        state: &NativeShellFrameState,
    ) -> Result<RenderFrameStats, NativeShellError> {
        let _ = state.solve_layout();
        self.frame_count += 1;
        Ok(RenderFrameStats {
            frame_index: self.frame_count,
            draw_ops: 1,
            active_tab_is_ntp: state.active_tab_is_ntp,
            driver_kind: D3dDriverKind::Stub,
            target_kind: RenderTargetKind::HeadlessStub,
            physical_width: self.width,
            physical_height: self.height,
        })
    }

    fn viewport_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn dpi_scale(&self) -> f32 {
        self.dpi_scale
    }

    fn driver_kind(&self) -> D3dDriverKind {
        D3dDriverKind::Stub
    }

    fn render_target_kind(&self) -> RenderTargetKind {
        RenderTargetKind::HeadlessStub
    }

    fn has_direct_composition(&self) -> bool {
        false
    }

    fn frame_count(&self) -> u64 {
        self.frame_count
    }
}
