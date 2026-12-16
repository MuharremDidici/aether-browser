# PRD-03: Aether Browser v3.0 — Native Rust Chrome Shell & Dual-Mode Hybrid Architecture

**Milestone:** v3.0 (Phase 3.x Dual-Mode Native D2D Shell)  
**Status:** Phase 3.x Dual-Mode Live & Verified (`--native-shell` / `shellEngine: "native-d2d"` + Mode A `aura-webview`)  
**Release:** `v3.0.0` (built on `v2.9.2` baseline; Wave 8 `target/release/aether-browser.exe` · **21.03 MB / 22,049,792 bytes** · `SHA-256: 5B06545A79E2891E2AE423A15D6C1FAFBB700A2E0CB2DAB71E208FD742A147CA` · `tao` + `wry` + `webview2-com` + `aether-core` + `aether-shield` + `aether-tunnel` + `aether-vault`)  
**Target Platform:** Windows 10 / 11 (x64, `stable-x86_64-pc-windows-msvc`)  
**Owned Crate:** `crates/aether-shell-native` (**11 tests**: `6` unit + `5` `d2d_shell_integration`)

---

## 1. Executive Summary & Architectural Motivation

### 1.1 Why WebView2-Only Chrome Hits a Structural Ceiling (`aura-webview`)
In **Mode A (`aura-webview`)**, Aether Browser eliminated Electron and Node.js while shipping a **21.03 MB** native Rust binary (`cargo build --release`). However, in `aura-webview` mode, the browser chrome itself (caption bar, horizontal/vertical tab strips, Omnibox, toolbar buttons, popovers, and internal `aether://` pages) still runs inside a dedicated **Chrome UI WebView2** (`chrome_webview` built in `crates/aether-app/src/window_manager.rs`) loading React 19 + Tailwind CSS from `rust-embed` over `aether-chrome://localhost/index.html` (`crates/aether-app/src/assets.rs`).

That WebView2-for-chrome design imposes three structural ceilings that cannot be fully tuned away inside React/DOM:

1. **Chrome UI WebView2 Process & Cold-Start Ceiling:**
   - `aura-webview` instantiates a Chromium-backed `chrome_webview` (`Profiles/persist:chrome` alongside `SharedTabEnvManager` for web content), spawning **7 processes** and **446.9 MB** Total WS (`396.6 MB` Total Private) with **1081.7 ms** cold boot on Windows 11.
   - Startup must wait for Chrome WebView2 environment creation, `aether-chrome://` asset fetch, V8 JS parse, React 19 hydration across granular split contexts (`src/renderer/src/store/contexts.ts`), and an initial `chrome:ready` + `window:set-insets` IPC roundtrip before chrome bounds settle.

2. **`HRGN` Cutout Complexity & GDI Region Overhead:**
   - Because Win32 child `HWND`s do not natively alpha-blend HTML overlays over sibling child WebView2 surfaces, `aura-webview` uses `OverlayCutoutSync` (`src/renderer/src/App.tsx`) + `window:set-overlay-cutouts` + `crates/aether-app/src/webview2_hooks/cutouts.rs` (`set_tab_webview_bounds_and_cutouts_sync`, `apply_webview_cutouts`, `apply_rgn_to_hwnd`).
   - Every time an Omnibox dropdown, popover, context menu, or toast opens/moves over live video, React measures DOM `[data-aether-cutout="true"]` bounding rects, serializes `OverlayCutoutRect` JSON over `window.ipc`, and Rust computes `RegionSignature` hashes and invokes Win32 `CreateRoundRectRgn` / `CombineRgn(..., RGN_DIFF)` / `SetWindowRgn` on the child tab `HWND`.
   - Even with `RegionSignatureCache` (512-entry LRU) and `clamp_cutout_radius` guards, `SetWindowRgn` forces synchronous GDI region clipping and requires `is_full_viewport_cutout` + `window:set-overlay-visible` workarounds for full-screen scrims (`ReaderOverlay`, `RegionCaptureOverlay`).

3. **WebView2 Z-Order & Focus Latency:**
   - Cutout layering requires keeping `chrome_webview` pinned at `HWND_BOTTOM` (`webview2_hooks::send_webview_to_bottom`) beneath active tab WebView2 `HWND`s (`bring_webview_to_top` / `layout_webviews_with_metrics` in `crates/aether-app/src/browser/layout_chrome.rs`).
   - Focus ownership requires explicit state-machine coordination (`FocusOwner::{ChromeUi, ContentTab}`, `CHROME_FOCUS_SUPPRESS_WINDOW = 200 ms`, `should_ignore_chrome_focus`, `decide_focus_restore_target` in `crates/aether-app/src/browser/focus_cutouts.rs`, plus `WM_SETFOCUS` -> `UserEvent::RestoreWindowFocus` in `crates/aether-app/src/window_subclass.rs`).
   - Snap Layouts (`HTMAXBUTTON`) in `aura-webview` requires the React DOM to measure `[data-aether-max-button="true"]` and ship `maxButtonRect` asynchronously via `window:set-insets` into `window_subclass.rs::MAX_BUTTON_RECTS` so `WM_NCHITTEST` (`hit_test_max_button_rect`) can answer Windows synchronously.

### 1.2 Phase 3.x Dual-Mode Native D2D Shell Reality
**Phase 3.x (`--native-shell` / `shellEngine: "native-d2d"`)** implements the **native Rust chrome shell (`crates/aether-shell-native`)** rendered directly via hardware-accelerated Windows composition (**Direct2D + DirectWrite + D3D11 + DirectComposition**), while keeping **OS-shared Microsoft Edge WebView2 (`SharedTabEnvManager`)** for untrusted web page rendering and preserving Aether's security, container, Shield, Tunnel, and Vault guarantees. On Windows 11, `--native-shell` launches in **457.6 ms** (**2.36x faster** than `aura-webview`) inside **1 process** (`aether-browser.exe` only) at **82.0 MB** Working Set (**81.7% lower RAM**) and **85.83 MB** Private Bytes (**78.4% lower**).

---

## 2. Hybrid Transition Architecture

v3.0 adopts an **incremental Hybrid Shell Architecture** rather than a risky big-bang rewrite of every browser sub-page:

### 2.1 Layer Ownership in v3.0

| Layer | Mode A (`aura-webview`) Owner | Mode B (`native-d2d` / v3.0 Hybrid) Owner | Rationale |
| :--- | :--- | :--- | :--- |
| **Outer Window Frame & DWM Backdrop** | `tao` + `compositor.rs` + `window_subclass.rs` | `tao` / Win32 + `aether-shell-native` + `compositor.rs` | Immediate native first paint (`< 150 ms`), synchronous `WM_NCHITTEST` without DOM roundtrips. |
| **Always-Visible Chrome** (Caption bar, Horizontal/Vertical Tab Strip, Omnibox surface, Navigation cluster, Window controls, Split divider, Status pill) | React 19 inside `chrome_webview` (`AuraCaptionBar`, `UnifiedIslandBar`, `Titlebar`, `VerticalTabBar`, `Omnibox`, `WindowControls`) | **Native Rust (`crates/aether-shell-native`)** | Eliminates permanent Chrome WebView2 process, V8 heap, and `maxButtonRect` async IPC. |
| **Floating Chrome Overlays** (Omnibox autocomplete, Popovers, Context menus, Toasts) | `chrome_webview` + `SetWindowRgn` cutouts (`cutouts.rs`) | **Native DirectComposition Visual Layer** (above WebView2 host or `ICoreWebView2CompositionController`) | Hardware-composited per-pixel alpha, rounded corners, and `0` GDI `HRGN` cutout glitches. |
| **Web Content Tabs** (`http://`, `https://`) | Per-workspace `WebContext` WebView2 (`Profiles/<partition>/`) | **OS WebView2** (unchanged AppContainer isolation + `webview2_hooks/`) | Retains 100% web compatibility, 4-engine `adblock-rust`, `aether-tunnel`, `TrySuspend()`, and OS security updates. |
| **Heavy Internal Pages** (`aether://settings`, `aether://vault`, `aether://history`, `aether://newtab`, `bookmarks`, `downloads`, `performance`, `error`) | React `InternalPageRouter.tsx` inside `chrome_webview` | **Incremental Migration:** On-demand embedded WebView2 in Phase 3.1 -> Native Rust views in Phases 3.2–3.4 | Avoids blocking v3.0 chrome launch on rewriting complex pages (`SettingsPage`, `VaultPage`, `HistoryPage`, `NewTabPage`), while freeing idle RAM when no internal page tab is open. |

### 2.2 Chrome Layout Styles Preserved
`crates/aether-shell-native` preserves all three Mode A shell geometries (`chromeStyle`: `'island'`, `'spatial'`, `'classic'`) plus **Compact Mode**, **Zen Mode (`Alt+Z`)**, **Split View (`Ctrl+\`)**, and **Framed Rounded Stage (`framedCanvas`)**:
- **Unified Island (`island`, default):** Single integrated top bar (`50 px` standard / `44 px` compact) combining window drag area, container badge, tab strip, Omnibox capsule, toolbar actions, and Win32 window controls.
- **Spatial Studio (`spatial`):** `32 px` `AuraCaptionBar` on top + collapsible/resizable vertical tab & workspace rail (`200–320 px` default range, collapsed icon rail `52 px`) on the left.
- **Classic (`classic`):** `34 px` tab strip + `50 px` navigation/Omnibox toolbar (`84 px` combined top inset matching `ChromeLayoutInsets::default().top == 84`).
- **Zen Mode (`Alt+Z`):** Chrome insets collapse to `0 px` content margins with a transient native floating command pill on hover/hotkey.

### 2.3 Incremental Migration of Internal Pages (`InternalPageRouter.tsx`)
In Mode A (`aura-webview`, `src/renderer/src/components/pages/InternalPageRouter.tsx`), internal `aether://` routes mount inside `chrome_webview`. In Mode B / v3.0:
1. **Phase 3.1 (Native Chrome + On-Demand Internal Host):** Always-visible chrome moves to `aether-shell-native`. Opening `aether://settings`, `aether://vault`, `aether://history`, or `aether://newtab` lazily spawns a single shared internal-UI WebView2 (hibernated/destroyed after idle timeout when no `aether://` tab is visible), preserving all `IPC_INVOKE` contracts in `src/shared/ipc.ts`.
2. **Phase 3.2 (`NewTabPage` & `ErrorPage` Native):** Native Rust New Tab canvas (clock, search capsule, pinned shortcuts, Eco/Shield stats) so opening a new tab (`Ctrl+T`) renders in `< 10 ms` with **0 WebView2 allocation** until the user navigates to an external URL.
3. **Phase 3.3 (`HistoryPage`, `BookmarksPage`, `DownloadsPage`, `PerformancePage` Native):** Virtualized Rust list views backed directly by `aether-core` storage & `telemetry.rs` with zero JSON-RPC serialization overhead.
4. **Phase 3.4 (`SettingsPage` & `VaultPage` Native):** Native form controls, TOTP countdown ring (`aether-vault::totp`), and Vault unlock/health UI, retiring the last `chrome_webview` React bundle from runtime memory.

---

## 3. Engine & UI Framework Trade-off Analysis

### 3.1 Chrome UI Renderer: Native Direct2D + DirectComposition / Win32 vs. GPUI / Vello

| Criterion | Native Direct2D + DirectComposition / Win32 (Recommended) | GPUI / Vello (`wgpu` / Compute Shaders) |
| :--- | :--- | :--- |
| **Binary Footprint Delta** | **~0.5–1.5 MB** (uses existing `windows` crate Win32/D2D/DWrite/DComp bindings already present in `Cargo.toml` / `crates/aether-app/Cargo.toml`) | **+8–18 MB** (`wgpu`, DX12/Vulkan shader compiler or precompiled SPIR-V/WGSL pipelines, glyph atlas runtime) |
| **Cold Startup to First Paint** | **~25–60 ms** (HWND + D3D11/D2D device + DComp visual commit; zero shader pipeline compilation) | **~120–280 ms** (adapter enumeration, `wgpu` device creation, compute/render pipeline warm-up) |
| **Idle GPU & Battery (Eco Mode)** | **~0% idle GPU** — retained DComp visual tree; zero redraws when static; native Windows 11 **Mica (`DWMSBT_MAINWINDOW`)** & **Acrylic** handled by DWM | Higher baseline VRAM + GPU compute pass overhead on integrated GPUs; Mica requires custom Win32 backdrop bridge anyway |
| **Text Quality & Accessibility** | Native **DirectWrite / ClearType** subpixel anti-aliasing + native Windows UI Automation (UIA) / screen-reader integration for Omnibox & tabs | Custom SDF/atlas text rasterizer (differs from Windows system font hinting); requires custom UIA bridge |
| **WebView2 Layering & Cutouts** | Native `IDCompositionVisual` tree + `ICoreWebView2CompositionController` (or layered DComp overlay surface) eliminates `SetWindowRgn` GDI cutouts cleanly | Must still bridge `wgpu` swapchain into DirectComposition surface to composite above/around WebView2 without `HRGN` |
| **Cross-Platform Portability** | Windows-specific (matches Aether's Windows 10/11 x64 target) | Cross-platform (macOS Metal / Linux Vulkan), not required for v3.0 Windows target |
| **Implementation Complexity** | Medium (explicit retained widget/layout layer in `aether-shell-native`, isolated from Win32 backend via traits) | Medium-High (fast-moving upstream APIs, `wgpu` version churn, custom IME/text-input integration on Win32) |

**Decision:** **Native Direct2D + DirectWrite + DirectComposition / Win32** is selected for v3.0 because it maximizes cold-start speed (`< 150 ms`), minimizes idle RAM/GPU (`~80–120 MB`, `~0%` idle GPU), delivers native ClearType + DWM Mica/Acrylic + UIA accessibility, and keeps `aether-shell-native`'s layout, hit-testing, and theming **100% pure Rust and unit-testable** independent of Win32 rendering APIs.

### 3.2 Strategic Web Engine Evaluation Matrix: System WebView2 vs. CEF

| Evaluation Dimension | System Microsoft Edge WebView2 (Mode A & Mode B Web Content) | CEF (Chromium Embedded Framework) |
| :--- | :--- | :--- |
| **Binary / Installer Size** | **21.03 MB (`22,049,792` bytes)** dual-mode single binary (vs. `~17–18 MB` target if `out/renderer/` React bundle is fully retired post-Phase 3.4) | **~150 MB+** bundled (`libcef.dll`, `icudtl.dat`, `v8_context_snapshot.bin`, locales, pak files) |
| **Security Patch Cadence** | **Automatic OS-level evergreen updates** via Microsoft Edge WebView2 Runtime on Windows 10/11 | **Manual Aether rebuild & re-release required** for every Chromium zero-day CVE |
| **Memory & Process Sharing** | Shared OS WebView2 binaries & `SharedTabEnvManager` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled` over single Direct HTTP/3 QUIC env); `TrySuspend()` yields **0% CPU/GPU** | Dedicated private Chromium multi-process tree; higher baseline RAM (+120–200 MB) and disk cache |
| **Aether Security & Privacy Superpowers** | Verified in Waves 1–8: `add_WebResourceRequested` 4-engine `adblock-rust` (`evaluate_network_request_fast`), `$redirect` surrogates, built-in scriptlets, `aether-tunnel` (`.onion` v3 + bridges + `BasicAuthenticationRequested`), closed Shadow-DOM autofill, `CapturePreview` live thumbnails, CDP `Network.emulateNetworkConditions`, `SetMemoryUsageTargetLevel(LOW)` | Equivalent `CefRequestHandler` / `CefResourceRequestHandler` / proxy hooks exist, but require rewriting all `webview2_hooks/` COM integrations from scratch |
| **Chrome Extensions (MV3) & OSR** | Pure-Rust zip-slip-safe MV3/Chrome extension extractor (`64 MB / 2,048` file caps, `CRX2`/`CRX3`/`ZIP`) + WebView2 COM extension lifecycle (scoped to WebView2 APIs rather than full Chrome store parity) | **Full Chrome extension API surface** and **Off-Screen Rendering (OSR)** texture sharing |
| **Self-Updater & Bandwidth Impact** | Single release binary remains ~21 MB (`updater.rs` SHA-256 + `ed25519-dalek::verify_strict` verified) | ~150 MB+ release downloads per patch |

**Decision:** **Retain OS-shared Microsoft Edge WebView2** as the web rendering engine alongside `aether-shell-native`. Mode B (`--native-shell` / `shellEngine: "native-d2d"`) already eliminates the Chrome/NTP WebView2 process overhead (**1 process, 457.6 ms cold boot, 82.0 MB WS**) while preserving every security, Shield, Tunnel, and resource-limiter capability. CEF remains unnecessary unless full Chrome desktop store extension parity becomes a primary product requirement.

---

## 4. `crates/aether-shell-native` Specification

> **Phase 3.x Deliverable Status:** `crates/aether-shell-native` (`edition = "2021"`, `license = "MIT"`) builds and passes **11 automated tests** (`6` unit + `5` `d2d_shell_integration`) inside the workspace (`cargo test --workspace --no-fail-fast`, `cargo clippy --workspace --all-targets -- -D warnings`) and powers Mode B (`--native-shell` / `shellEngine: "native-d2d"`) via **Direct2D + DirectWrite + D3D11 + DirectComposition**.

### 4.1 Workspace & Module Layout
```text
crates/aether-shell-native/
├── Cargo.toml                  # Depends on aether-core (models/layout), serde; optional windows DWM/D2D backend
├── benches/ (or tests/)        # Sub-millisecond layout + hit-test + token resolution benchmark & parity tests
└── src/
    ├── lib.rs                  # Public API surface & crate docs
    ├── layout.rs               # ShellLayoutConfig, ShellMode, ChromeStyle, ShellLayout, TabStripGeometry
    ├── hit_test.rs             # HitTestResult, InteractiveRegion, hit_test_shell() (borders, HTMAXBUTTON, caption, exclusions)
    ├── theme.rs                # ThemeTokens, ThemePreset, HighContrast/Eco flags, parity with index.css & compositor.rs
    ├── compositor.rs           # BackdropMaterial, CornerStyle, DwmCompositorSpec, CompositorBackend trait + Noop/Win32 spec
    └── bench.rs                # Deterministic sub-millisecond frame-budget harness (layout + hit-test + token resolve)
```

### 4.2 Pure-Rust Responsive Layout Solver (`layout.rs`)
The layout solver replaces DOM Flexbox + `ResizeObserver` + async `window:set-insets` with deterministic, integer/logical-to-physical DPI-safe geometry compatible with `aether_core::layout::{compute_single_bounds, compute_split_bounds}` and `ChromeLayoutInsets`:

- **Inputs (`ShellLayoutConfig`):**
  - `viewport_width: f32`, `viewport_height: f32` (logical DIPs, clamped `>= 0.0`, NaN/Inf sanitized)
  - `dpi_scale: f32` (e.g. `1.0`, `1.25`, `1.5`, `2.0`; clamped to `[0.5, 4.0]`)
  - `chrome_style: ChromeStyle` (`Island`, `Spatial`, `Classic`)
  - `compact_mode: bool`, `zen_mode: bool`, `is_maximized: bool`, `is_fullscreen: bool`
  - `vertical_tabs: bool`, `vertical_rail_width: f32` (clamped `180.0..=360.0`, or `52.0` when `vertical_collapsed`)
  - `bookmarks_bar_visible: bool`, `split_enabled: bool`, `split_ratio: f32` (`0.20..=0.80`)
  - `tab_count: usize`, `pinned_count: usize`
- **Outputs (`ShellLayout`):**
  - `caption_rect: ShellRect` — `0` height in fullscreen/Zen; `32 px` in `Spatial`, `44 px` (compact) or `50 px` (standard) in `Island`, `34 px` tab strip + `50 px` toolbar (`84 px` total) in `Classic`.
  - `window_controls: WindowControlRects` — exact `minimize`, `maximize`, `close` rects (`46 x caption_h` standard or `36 x 28` compact pill), top-right aligned.
  - `tab_strip_rect: ShellRect` and per-tab `tab_rects: Vec<ShellRect>` (or scrollable virtual range for `tab_count > 12`, preserving `34 px` horizontal tab height / `36 px` vertical row height and compact `32 px` pinned slots).
  - `omnibox_rect: ShellRect` — centered/flex-allocated capsule (`min 180 px`, preferred `340–440 px` matching `UnifiedIslandBar.tsx`, collapsing gracefully on narrow `520 px` min windows).
  - `vertical_rail_rect: Option<ShellRect>` — active in `Spatial` or `vertical_tabs` modes unless `zen_mode` or `is_fullscreen`.
  - `content_insets: ChromeLayoutInsets` — exact 1:1 output feeding `aether_core::layout::compute_single_bounds` / `compute_split_bounds` and `split_divider_rect: Option<ShellRect>`.
  - `interactive_exclusions: Vec<InteractiveRegion>` — ordered list of interactive chrome rects (window controls, tab items, new-tab button, Omnibox, navigation cluster, Shield/Tunnel/Eco/Menu buttons) used directly by `hit_test.rs`.

### 4.3 Deterministic Hit-Testing (`hit_test.rs`)
Unifies and eliminates the split between `window_subclass.rs::hit_test_frameless` and React's `-webkit-app-region: drag` / `MAX_BUTTON_RECTS` async IPC:

- **`HitTestResult` Enum (1:1 Win32 `WM_NCHITTEST` mapping):**
  - `ResizeBorder(ResizeEdge)` — `TopLeft`, `Top`, `TopRight`, `Left`, `Right`, `BottomLeft`, `Bottom`, `BottomRight` (maps to `HTTOPLEFT`..`HTBOTTOMRIGHT`). Disabled automatically when `is_maximized || is_fullscreen`. Border thickness = `(6.0 * dpi_scale).round().max(4.0)` physical px (matching `window_subclass.rs` line 305).
  - `MaximizeButton` (`HTMAXBUTTON`) — enables native Windows 11 Snap Layouts flyout on hover/long-hover with **0 IPC delay** because `window_controls.maximize` comes directly from `ShellLayout`. Disabled when `is_fullscreen` or an interactive modal overlay covers controls.
  - `MinimizeButton` / `CloseButton` / `ClientInteractive(InteractiveKind)` — interactive chrome controls (`HTCLIENT` so native hover/click state machines handle press/release cleanly).
  - `CaptionDrag` (`HTCAPTION`) — any point inside `caption_rect` (or empty tab strip space) that does **not** fall inside `interactive_exclusions` or `ResizeBorder`; enables synchronous Win32 native window drag and caption double-click maximize/restore.
  - `ClientContent` (`HTCLIENT`) — web content / split divider / vertical rail client area.
- **Invariant:** Every interactive rect (`window_controls`, tabs, Omnibox, action pills) is tested *after* resize borders (when non-maximized) and *before* `CaptionDrag`, guaranteeing resize edges and interactive buttons never get swallowed by `HTCAPTION`.

### 4.4 Theme Tokens & Eco / High-Contrast Parity (`theme.rs`)
Pure-Rust `ShellThemeTokens` struct matching `src/renderer/src/index.css` and `crates/aether-app/src/compositor.rs::resolve_theme_spec`:
- **Supported Presets (`ThemePreset`):** `Light` (Porcelain/Alabaster `#eceff5` bg, `#ffffff` surface, `#0f172a` text, `colorref: 0x00F5_EFEC`), `Dark` (Obsidian-Slate `#0e1016` bg, `#161a24` surface, `#f3f5f9` text, `colorref: 0x0016_100E`), `Paper` (`#f3ede0` bg, `#fdfaf3` surface, `colorref: 0x00E0_EDF3`), `Midnight` (`#000000` OLED), `Nord`, `RosePine`, `Forest`, plus `PrivateOverride` (Obsidian-Violet accent `#a78bfa` / `#6d28d9`).
- **Accessibility & Eco Modifiers (`ThemeModifiers`):**
  - `high_contrast: bool` — enforces AAA `>= 7:1` foreground/background contrast (`#000000` on `#ffffff` in Light; `#ffffff` on `#000000` in Dark), `1–2 px` crisp borders, `glass_opacity: 1.0`, `backdrop_blur: false`, `shadow_enabled: false`.
  - `eco_reduced_motion: bool` — active under `Eco` / `Ultra-Eco` or OS `prefers-reduced-motion`; forces `backdrop_blur: false`, `transition_ms: 0`, `spinner_animations: false`, solid surface backgrounds (`--aether-surface` / `--aether-elevated`).
- **ARGB / `COLORREF` Helpers:** Deterministic `Rgba8` -> Win32 `COLORREF` (`0x00BBGGRR`) and Direct2D `D2D1_COLOR_F` (`[f32; 4]`) conversions, plus WCAG contrast-ratio assertion helpers tested in CI.

### 4.5 DWM Compositor Abstraction (`compositor.rs`)
Decouples layout/theme state from Win32 DWM/DirectComposition calls:
- **`BackdropMaterial`:** `Mica` (`DWMSBT_MAINWINDOW = 2`), `MicaAlt` (`DWMSBT_TABBEDWINDOW = 4`), `Acrylic` (`DWMSBT_TRANSIENTWINDOW = 3`), `Solid` (`DWMSBT_NONE = 1`, forced automatically when `eco_reduced_motion || high_contrast`).
- **`CornerStyle`:** `Rounded` (`DWMWCP_ROUND = 2`, default desktop) vs `Square` (`DWMWCP_DONOTROUND = 1`, forced when `is_fullscreen || is_maximized`).
- **`DwmWindowPolicy`:** Pure-Rust calculation deriving `(BackdropMaterial, CornerStyle, use_dark_mode, bg_colorref, blur_enabled)` from `(ThemePreset, ThemeModifiers, WindowGeometryFlags)`.
- **`CompositorBackend` Trait:** Abstracts `apply_policy(&mut self, hwnd_raw: isize, policy: DwmWindowPolicy)` and `begin_frame()` / `end_frame()` so tests run against a `RecordingCompositor` mock on any platform while `aether-app` wires the Win32 `DwmSetWindowAttribute` + DirectComposition implementation.

### 4.6 Sub-Millisecond Frame Benchmark & Test Harness (`bench.rs`)
- Provides a deterministic `run_shell_frame_pass(config, theme_req, pointer_probe)` pipeline (solve `ShellLayout` -> resolve `ShellThemeTokens` -> compute `DwmWindowPolicy` -> execute `hit_test_shell`).
- Built-in unit tests assert correctness across `100%` / `125%` / `150%` / `200%` DPI, `520x420` min size to `3840x2160` 4K, 1 to 100 tabs, Split View, Zen Mode, Fullscreen, and High-Contrast AAA contrast ratios.
- Benchmark test verifies **1,000 consecutive full layout + hit-test + token passes complete well under budget (`< 1 ms` per frame; target `< 50 us` per pass in release, `< 500 us` even in unoptimized debug builds)** with zero heap churn on hot hit-test paths.

---

## 5. Live Dual-Mode Measurements vs. Long-Term v3.0 Targets

Measured live on Windows 11 (`out/ui-e2e-report.json` for Mode A `aura-webview` and live `--native-shell` harness for Mode B `native-d2d`):

| Metric | Mode A — `aura-webview` (Measured Live) | Mode B — `--native-shell` / `native-d2d` (Measured Live) | Long-Term Target / Architectural Mechanism |
| :--- | :--- | :--- | :--- |
| **Visible HWND & Cold Boot** | HWND `8784986` · **1081.7 ms** (`<= 2500 ms` budget) | HWND `5245546` (`1334x848`) · **457.6 ms** (**2.36x faster**) | Direct Win32 HWND + DWM Mica + Direct2D / DirectWrite / D3D11 / DirectComposition without waiting for Chrome/NTP WebView2 |
| **Process Count** | **7 processes** (`<= 10`) | **1 process** (`aether-browser.exe` only) | Zero Chrome/NTP WebView2 processes on launch in Mode B |
| **Working Set (RAM)** | **56.3 MB** Host WS (`<= 75 MB`) · **446.9 MB** Total WS (`<= 475 MB`) | **82.0 MB** Host / Total WS (**81.7% lower RAM** vs `446.9 MB`) | Eliminates Chrome/NTP WebView2 renderer & GPU/V8 heap |
| **Private Bytes** | **396.6 MB** Total Private | **85.83 MB** Total Private (**78.4% lower** vs `396.6 MB`) | Single-process native D2D shell footprint |
| **Lifecycle & Profile Isolation** | Maximize/restore, resize (`1528x960`), sidebar (`360.8 px`), clean teardown (`exitCode=0`), zero host profile pollution (**8/8 PASS**) | Clean graceful `WM_CLOSE` teardown (`exitCode=0`), zero host profile pollution | Both modes verified clean on teardown |
| **UI Transition Frame Rate** | Smooth DOM/CSS (`0` `transition-all` / `transition-[width]`, `html.aether-mica` zero blur) | Hardware DirectComposition visual tree + sub-ms Rust `ShellLayout` | Target: `120 / 144 FPS` hardware transitions (Performance/Balanced) / `0 ms` instant (Ultra-Eco) |
| **Layout + Hit-Test Frame Time** | Async DOM `window:set-insets` + `SetWindowRgn` cutouts | Synchronous Rust `ShellLayout` + `hit_test_shell` (`< 1 ms` frame harness) | Pure-Rust `ShellLayout` + `hit_test_shell` inside `WM_NCHITTEST` / `WM_SIZE` |
| **Native Binary Size** | **21.03 MB** (`22,049,792` bytes, dual-mode) | **21.03 MB** (`22,049,792` bytes, dual-mode) | Long-term `~17–19 MB` only if `out/renderer/` React bundle is retired post-Phase 3.4 |

---

## 6. v3.0 Hybrid System Architecture Diagram

```mermaid
flowchart TB
    subgraph OS["Windows 10 / 11 OS Process Space"]
        subgraph NativeHost["Native Rust Process (aether-browser.exe)"]
            APP["aether-app (tao Event Loop, window_manager, window_subclass)"]
            SHELL["crates/aether-shell-native (ShellLayout, HitTest, ThemeTokens, DwmPolicy)"]
            D2D["Direct2D / DirectWrite / D3D11 / DirectComposition Visual Tree"]
            DWM["compositor.rs (DWM Mica, Rounded Corners, Immersive Dark Mode)"]
            CORE["crates/aether-core (Storage, Hibernation, Omnibox, Models, DXGI/PDH Telemetry)"]
            SHIELD["crates/aether-shield (4-Engine adblock-rust, evaluate_network_request_fast, Scriptlets)"]
            TUNNEL["crates/aether-tunnel (Lazy 0-thread, DoH, DPI, Arti/Tor .onion v3 + bridges)"]
            VAULT["crates/aether-vault (AES-256-GCM, Cards/Addresses, scrypt, TOTP, Zeroize)"]
        end

        subgraph WebLayer["OS Edge WebView2 Sandboxed Content Processes (SharedTabEnvManager)"]
            TAB1["Shared Direct HTTP/3 QUIC Env (--enable-quic, SetProfileName per Workspace)"]
            TAB2["Lazy Tunneled Env (Live Migration + Lazy Spare Pre-Warming)"]
            SUSP["Suspended Tabs (TrySuspend 0% CPU/GPU) & Hibernated Tabs (0 MB)"]
            INTERN["On-Demand Internal Pages WebView2 (Phase 3.1 Transitional Only)"]
        end
    end

    APP --> SHELL
    SHELL -->|"Sub-ms Geometry & Hit-Test"| D2D
    SHELL -->|"DwmWindowPolicy"| DWM
    APP --> CORE
    APP --> SHIELD
    APP --> TUNNEL
    APP --> VAULT
    D2D -->|"Hardware Composition (Zero HRGN Cutouts)"| WebLayer
    APP -->|"add_WebResourceRequested, TrySuspend, Bounds"| TAB1
    APP -->|"Partition Isolation & Proxy Auth"| TAB2
    APP -->|"Lazy Spawn / Idle Destroy"| INTERN
```

---

## 7. Phased Rollout Plan, Risks & Mitigations, Acceptance Criteria & Scope Boundaries

### 7.1 Phased Rollout Plan

| Phase | Scope | Key Deliverables | Status / Exit Gate |
| :--- | :--- | :--- | :--- |
| **Phase 3.0 (Foundation)** | Pure-Rust `crates/aether-shell-native` crate added to Cargo workspace | `ShellLayout`, `hit_test_shell`, `ShellThemeTokens`, `DwmCompositorSpec`, sub-ms benchmark harness. | **Done** (`cargo test --workspace --no-fail-fast`: **578** Rust tests incl. **11** `aether-shell-native` tests, zero Clippy warnings). |
| **Phase 3.x (Dual-Mode Native D2D Shell)** | Direct2D + DirectWrite + D3D11 + DirectComposition native chrome behind `--native-shell` / `shellEngine: "native-d2d"` alongside Mode A (`aura-webview`) | Live HWND `5245546` (`1334x848`), **457.6 ms** cold boot (**2.36x faster**), **1** process, **82.0 MB** WS (**81.7% lower RAM**), **85.83 MB** Private (**78.4% lower**), clean `WM_CLOSE` teardown (`exitCode=0`), zero host profile pollution. | **Verified Live on Windows 11** alongside Mode A (`8/8` UI E2E Gate PASS). |
| **Phase 3.2–3.4 (Incremental Heavy Page Retirement)** | Native replacement of remaining heavy internal React views (`NewTabPage`, `HistoryPage`, `SettingsPage`, `VaultPage`, `ExtensionsPage`) | Optional full retirement of `out/renderer/` React bundle from `aether-browser.exe` once dual-mode transition completes. | Planned / Incremental. |

### 7.2 Risks & Mitigations

| Risk | Severity | Mitigation |
| :--- | :---: | :--- |
| **WebView2 HWND vs. DirectComposition Z-order/input conflicts** when native popovers overlap a live WebView2 tab | High | Use `ICoreWebView2CompositionController` (visual hosting inside DirectComposition) or a dedicated layered DComp popup HWND owned by the top-level window rather than GDI `SetWindowRgn`; validate focus & IME input routing with automated Win32 tests. |
| **Omnibox IME / RTL / Complex Script editing parity** compared to Chromium `<input>` | High | Use Windows Text Services Framework (TSF) / DirectWrite `IDWriteTextLayout` or hosted native Win32 Edit/RichEdit control styled via Direct2D for CJK, Turkish (`İ`/`ı`/`ğ`/`ş`), and RTL caret/composition accuracy. |
| **5-Locale i18n & Theme Drift** between React `src/renderer/src/i18n/` and native Rust chrome | Medium | Share canonical locale JSON/keys (`TR`, `EN`, `DE`, `FR`, `ES`) and theme palette constants at build time via `build.rs` or `aether-core` codegen, verified by parity unit tests. |
| **Feature Regressions During Hybrid Migration** (e.g. `Settings`, `Vault`, `Tunnel` popovers) | Medium | Keep `chrome_webview` path behind a clean runtime/compile boundary through Phase 3.1 until automated UI/integration checks confirm parity; migrate heavy internal pages incrementally. |
| **Snap Layouts / Multi-Monitor DPI Scaling Bugs** | Medium | Centralize all DPI rounding in `aether-shell-native::layout` + `hit_test`, matching `window_subclass.rs` `GetDpiForWindow` and `FULLSCREEN_STATE` multi-monitor `rcMonitor` invariants. |

### 7.3 Acceptance Criteria Checklist (Milestone v3.0 / Wave 8 Status)
- [x] **Workspace Integration (Phase 3.0):** `crates/aether-shell-native` compiles cleanly in `Cargo.toml` workspace; `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast` (**578** Rust tests including **11** `aether-shell-native` tests), and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- [x] **Layout & Hit-Test Parity:** `ShellLayout` produces exact `ChromeLayoutInsets` matching `aether-core::layout::{compute_single_bounds, compute_split_bounds}` across `Island`, `Spatial`, `Classic`, `Compact`, `Split`, `Zen`, and `Fullscreen` modes; `hit_test_shell` passes boundary tests for all 8 resize edges, `HTMAXBUTTON`, `HTCAPTION`, and interactive exclusions across `1.0x`, `1.25x`, `1.5x`, and `2.0x` DPI.
- [x] **Theme & Accessibility Parity:** `ShellThemeTokens` implements `Light`, `Dark`, `Paper`, `Midnight`, `Nord`, `RosePine`, `Forest`, `HighContrast` (`>= 7:1` AAA contrast), and `Eco` reduced-motion (`backdrop_blur = false`, `transition_ms = 0`).
- [x] **Sub-Millisecond Budget:** Frame benchmark harness verifies layout + hit-test + theme + DWM policy pass executes in `< 1 ms`.
- [x] **Phase 3.x Dual-Mode Live Boot & Footprint (`--native-shell` / `native-d2d`):** Verified live on Windows 11 at **457.6 ms** cold boot (**2.36x faster** than Mode A `1081.7 ms`), **1** process (`aether-browser.exe` only), **82.0 MB** Host/Total WS (**81.7% lower RAM**), **85.83 MB** Total Private (**78.4% lower**), clean `WM_CLOSE` teardown (`exitCode=0`), and zero host profile pollution.
- [ ] **Full React Bundle Retirement (Phases 3.2–3.4):** Incremental migration of remaining heavy internal `aether://` pages so `out/renderer/` can be retired from `aether-browser.exe` when Mode A is deprecated.

### 7.4 Explicit Out-of-Scope / External Credential Notice
> [!IMPORTANT]
> **Commercial Windows Authenticode Code-Signing Certificate (`WINDOWS_SIGN_PFX`)** is an external release-signing credential and remains out of scope for workspace builds (Ed25519 manifest signing via `SHA256SUMS.txt.sig` + PE signature check hooks exist in `updater.rs` and `.github/workflows/release.yml`, and unsigned builds report `authenticodeSigned: false`). Hosted centralized cloud sync is also explicitly out of scope—sync intentionally uses user-controlled BYOS HTTPS endpoints and `.aethersync` E2EE bundles.
