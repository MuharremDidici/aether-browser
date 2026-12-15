# PRD-03: Aether Browser v3.0 — Native Rust Chrome Shell & Hybrid WebView2 Architecture

**Milestone:** v3.0 (Native Rust Chrome Shell)  
**Status:** Proposed Specification (Phase 3.0 Foundation Ready)  
**Baseline:** v2.6.8 (`aether-browser.exe` · `tao` + `wry` + `webview2-com` + `aether-core` + `aether-shield` + `aether-tunnel` + `aether-vault`)  
**Target Platform:** Windows 10 / 11 (x64, `stable-x86_64-pc-windows-msvc`)  
**Owned New Crate:** `crates/aether-shell-native`

---

## 1. Executive Summary & Architectural Motivation

### 1.1 Why v2.6.8 Hits a Chrome-UI Architectural Ceiling
In **v2.6.8**, Aether Browser successfully eliminated Electron and Node.js, shrinking the release binary (`cargo build --release`) to **~27–29 MB** while keeping idle CPU near **~0.1%**. However, the browser chrome itself (caption bar, horizontal/vertical tab strips, Omnibox, toolbar buttons, popovers, and internal `aether://` pages) still runs inside a dedicated **Chrome UI WebView2** (`chrome_webview` built in `crates/aether-app/src/window_manager.rs::build_chrome_webview_for_window`) loading React 19 + Tailwind CSS from `rust-embed` over `aether-chrome://localhost/index.html` (`crates/aether-app/src/assets.rs`).

That WebView2-for-chrome design imposes three structural ceilings that cannot be fully tuned away inside React/DOM:

1. **Chrome UI WebView2 Process & Cold-Start Ceiling:**
   - Every browser window instantiates a full Chromium-backed `chrome_webview` sharing `WindowManagerState::chrome_web_context` (`Profiles/persist:personal` in `window_manager.rs`), spawning Chromium renderer, GPU, and utility subprocesses purely to draw a 32–84 px top bar and side rail.
   - Cold startup (`< 500 ms` target in v2.6.8) must wait for WebView2 environment creation, `aether-chrome://` asset fetch, V8 JS parse, React 19 hydration across **27 split contexts** (`src/renderer/src/store/contexts.ts`), and an initial `chrome:ready` + `window:set-insets` IPC roundtrip before chrome bounds settle.
   - Idle RAM is inflated by an extra Chromium renderer + DOM/CSSOM/V8 heap (~60–110 MB) even when only one static web tab is open.

2. **`HRGN` Cutout Complexity & GDI Region Overhead:**
   - Because Win32 child `HWND`s do not natively alpha-blend HTML overlays over sibling child WebView2 surfaces, v2.6.8 uses `OverlayCutoutSync` (`src/renderer/src/App.tsx`) + `window:set-overlay-cutouts` + `crates/aether-app/src/webview2_hooks/cutouts.rs` (`set_tab_webview_bounds_and_cutouts_sync`, `apply_webview_cutouts`, `apply_rgn_to_hwnd`).
   - Every time an Omnibox dropdown, popover, context menu, or toast opens/moves over live video, React measures DOM `[data-aether-cutout="true"]` bounding rects, serializes `OverlayCutoutRect` JSON over `window.ipc`, and Rust computes `RegionSignature` hashes and invokes Win32 `CreateRoundRectRgn` / `CombineRgn(..., RGN_DIFF)` / `SetWindowRgn` on the child tab `HWND`.
   - Even with `RegionSignatureCache` (512-entry LRU) and `clamp_cutout_radius` guards, `SetWindowRgn` forces synchronous GDI region clipping, precludes arbitrary per-pixel drop shadows or translucent blur over video, and requires `is_full_viewport_cutout` + `window:set-overlay-visible` workarounds for full-screen scrims (`ReaderOverlay`, `RegionCaptureOverlay`).

3. **WebView2 Z-Order & Focus Latency:**
   - Cutout layering requires keeping `chrome_webview` pinned at `HWND_BOTTOM` (`webview2_hooks::send_webview_to_bottom`) beneath active tab WebView2 `HWND`s (`bring_webview_to_top` / `layout_webviews_with_metrics` in `crates/aether-app/src/browser/layout_chrome.rs`).
   - Focus ownership requires explicit state-machine coordination (`FocusOwner::{ChromeUi, ContentTab}`, `CHROME_FOCUS_SUPPRESS_WINDOW = 200 ms`, `should_ignore_chrome_focus`, `decide_focus_restore_target` in `crates/aether-app/src/browser/focus_cutouts.rs`, plus `WM_SETFOCUS` -> `UserEvent::RestoreWindowFocus` in `crates/aether-app/src/window_subclass.rs`).
   - Even Snap Layouts (`HTMAXBUTTON`) requires the React DOM to measure `[data-aether-max-button="true"]` and ship `maxButtonRect` asynchronously via `window:set-insets` into `window_subclass.rs::MAX_BUTTON_RECTS` so `WM_NCHITTEST` (`hit_test_max_button_rect`) can answer Windows synchronously.

### 1.2 v3.0 Vision
**Milestone v3.0** replaces the Chrome UI WebView2 with a **native Rust chrome shell (`crates/aether-shell-native`)** rendered directly via hardware-accelerated Windows composition (**Direct2D + DirectComposition / Win32 DWM**), while keeping **OS-shared Microsoft Edge WebView2** for untrusted web page rendering and preserving Aether's security, container, Shield, Tunnel, and Vault guarantees.

---

## 2. Hybrid Transition Architecture

v3.0 adopts an **incremental Hybrid Shell Architecture** rather than a risky big-bang rewrite of every browser sub-page:

### 2.1 Layer Ownership in v3.0

| Layer | v2.6.8 Owner | v3.0 Hybrid Owner | Rationale |
| :--- | :--- | :--- | :--- |
| **Outer Window Frame & DWM Backdrop** | `tao` + `compositor.rs` + `window_subclass.rs` | `tao` / Win32 + `aether-shell-native` + `compositor.rs` | Immediate native first paint (`< 150 ms`), synchronous `WM_NCHITTEST` without DOM roundtrips. |
| **Always-Visible Chrome** (Caption bar, Horizontal/Vertical Tab Strip, Omnibox surface, Navigation cluster, Window controls, Split divider, Status pill) | React 19 inside `chrome_webview` (`AuraCaptionBar`, `UnifiedIslandBar`, `Titlebar`, `VerticalTabBar`, `Omnibox`, `WindowControls`) | **Native Rust (`crates/aether-shell-native`)** | Eliminates permanent Chrome WebView2 process, V8 heap, and `maxButtonRect` async IPC. |
| **Floating Chrome Overlays** (Omnibox autocomplete, Popovers, Context menus, Toasts) | `chrome_webview` + `SetWindowRgn` cutouts (`cutouts.rs`) | **Native DirectComposition Visual Layer** (above WebView2 host or `ICoreWebView2CompositionController`) | Hardware-composited per-pixel alpha, rounded corners, and `0` GDI `HRGN` cutout glitches. |
| **Web Content Tabs** (`http://`, `https://`) | Per-workspace `WebContext` WebView2 (`Profiles/<partition>/`) | **OS WebView2** (unchanged AppContainer isolation + `webview2_hooks/`) | Retains 100% web compatibility, 4-engine `adblock-rust`, `aether-tunnel`, `TrySuspend()`, and OS security updates. |
| **Heavy Internal Pages** (`aether://settings`, `aether://vault`, `aether://history`, `aether://newtab`, `bookmarks`, `downloads`, `performance`, `error`) | React `InternalPageRouter.tsx` inside `chrome_webview` | **Incremental Migration:** On-demand embedded WebView2 in Phase 3.1 -> Native Rust views in Phases 3.2–3.4 | Avoids blocking v3.0 chrome launch on rewriting complex pages (`SettingsPage`, `VaultPage`, `HistoryPage`, `NewTabPage`), while freeing idle RAM when no internal page tab is open. |

### 2.2 Chrome Layout Styles Preserved
`crates/aether-shell-native` preserves all three v2.6.8 shell geometries (`chromeStyle`: `'island'`, `'spatial'`, `'classic'`) plus **Compact Mode**, **Zen Mode (`Alt+Z`)**, **Split View (`Ctrl+\`)**, and **Framed Rounded Stage (`framedCanvas`)**:
- **Unified Island (`island`, default):** Single integrated top bar (`50 px` standard / `44 px` compact) combining window drag area, container badge, tab strip, Omnibox capsule, toolbar actions, and Win32 window controls.
- **Spatial Studio (`spatial`):** `32 px` `AuraCaptionBar` on top + collapsible/resizable vertical tab & workspace rail (`200–320 px` default range, collapsed icon rail `52 px`) on the left.
- **Classic (`classic`):** `34 px` tab strip + `50 px` navigation/Omnibox toolbar (`84 px` combined top inset matching `ChromeLayoutInsets::default().top == 84`).
- **Zen Mode (`Alt+Z`):** Chrome insets collapse to `0 px` content margins with a transient native floating command pill on hover/hotkey.

### 2.3 Incremental Migration of Internal Pages (`InternalPageRouter.tsx`)
In v2.6.8 (`src/renderer/src/components/pages/InternalPageRouter.tsx`), internal `aether://` routes mount inside the permanent `chrome_webview`. In v3.0:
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

| Evaluation Dimension | System Microsoft Edge WebView2 (v2.6.8 & v3.0 Default) | CEF (Chromium Embedded Framework) |
| :--- | :--- | :--- |
| **Binary / Installer Size** | **~17–18 MB** single binary once embedded React UI is retired (vs ~27–29 MB in v2.6.8 with `out/renderer/` via `rust-embed`) | **~150 MB+** bundled (`libcef.dll`, `icudtl.dat`, `v8_context_snapshot.bin`, locales, pak files) |
| **Security Patch Cadence** | **Automatic OS-level evergreen updates** via Microsoft Edge WebView2 Runtime on Windows 10/11 | **Manual Aether rebuild & re-release required** for every Chromium zero-day CVE |
| **Memory & Process Sharing** | Shared OS WebView2 binaries & GPU/network infrastructure across Windows; `TrySuspend()` yields **0% CPU/GPU** | Dedicated private Chromium multi-process tree; higher baseline RAM (+120–200 MB) and disk cache |
| **Aether Security & Privacy Superpowers** | Proven in v2.6.8: `add_WebResourceRequested` 4-engine `adblock-rust` (`< 0.1 ms`), `$redirect` surrogates, 37+ scriptlets, `aether-tunnel` authenticated proxy (`add_BasicAuthenticationRequested`), per-workspace `Profiles/<partition>/` AppContainer isolation, CDP `Network.emulateNetworkConditions`, `SetMemoryUsageTargetLevel(LOW)` | Equivalent `CefRequestHandler` / `CefResourceRequestHandler` / proxy hooks exist, but require rewriting all `webview2_hooks/` COM integrations from scratch |
| **Chrome Extensions (MV3) & OSR** | No full Chrome Web Store `chrome.*` extension ecosystem; no raw pixel OSR buffer copy (uses HWND or `ICoreWebView2CompositionController`) | **Full Chrome extension API surface** and **Off-Screen Rendering (OSR)** texture sharing |
| **Self-Updater & Bandwidth Impact** | Delta/full release download remains ~18 MB (`updater.rs` SHA-256 verified) | ~150 MB+ release downloads per patch |

**Decision:** **Retain OS-shared Microsoft Edge WebView2** as the web rendering engine for v3.0. Moving Chrome UI to `aether-shell-native` shrinks the binary toward **~17–18 MB**, eliminates the permanent Chrome UI WebView2 overhead, and preserves every security, Shield, Tunnel, and resource-limiter capability built in v2.6.8. CEF remains a future optional build flavor only if full Chrome Web Store MV3 extension compatibility becomes a primary product requirement.

---

## 4. `crates/aether-shell-native` Foundation Specification

> **Phase 3.0 Deliverable Status:** `crates/aether-shell-native` is specified as a pure-Rust, workspace-ready foundation crate (`edition = "2021"`, `license = "MIT"`, zero heavy Win32 runtime side effects in its core layout/hit-test/theme/compositor-spec modules) so it can be built, tested (`cargo test -p aether-shell-native`), clippy-checked (`-D warnings`), and benchmarked in Phase 3.0 before swapping out `chrome_webview` in `aether-app`.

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

## 5. Quantitative v3.0 Performance Targets

Measured on the reference Windows 11 x64 system (Intel Core i5 / AMD Ryzen 5, 16 GB RAM, integrated GPU) compared against the v2.6.8 baseline:

| Metric | v2.6.8 Baseline (WebView2 Chrome UI) | v3.0 Target (Native Rust Shell) | Architectural Mechanism |
| :--- | :--- | :--- | :--- |
| **Cold Window Visible** (launch to painted interactive chrome) | `< 500 ms` | **`< 150 ms`** | Direct Win32 HWND + DWM Mica + Direct2D/DWrite paint without waiting for `chrome_webview`, V8, or React hydration. |
| **Idle RAM Footprint** (1 active static web tab, 10 background hibernated) | ~180–240 MB (host + Chrome WebView2 + 1 tab WebView2) | **`~80–120 MB`** | Permanent `chrome_webview` renderer + GPU/V8 heap eliminated from every window; native shell uses `< 8 MB`. |
| **UI Transition Frame Rate** (tab switch, drawer slide, hover, resize) | 60 FPS (DOM/CSS + `SetWindowRgn` sync) | **`120 / 144 FPS`** (Performance/Balanced) / `0 ms` instant (Eco) | Hardware vblank-aligned DirectComposition visual tree + sub-millisecond Rust `ShellLayout`. |
| **Cutout / Overlay Glitches** (popovers/toasts over 60 FPS video) | Rare GDI `SetWindowRgn` edge artifacts or 1-frame sync lag | **`0` cutout glitches** | GDI `HRGN` region carving (`cutouts.rs`) retired in favor of hardware DirectComposition layering. |
| **Layout + Hit-Test Frame Time** | Multi-millisecond DOM reflow + JSON-RPC `setInsets` | **`< 0.2 ms` (sub-millisecond)** | Pure-Rust `ShellLayout` + `hit_test_shell` executed synchronously inside `WM_NCHITTEST` / `WM_SIZE`. |
| **Idle CPU / GPU** | `~0.1%` CPU / `~0%` GPU | **`< 0.05%` CPU / `0%` GPU** | Retained DirectComposition scene; zero JS timers, zero DOM style recalculation, `TrySuspend()` on background web tabs. |
| **Native Binary Size** | `~27–29 MB` (with `out/renderer/` embedded) | **`~17–19 MB`** (post-Phase 3.4 when React bundle retires) | Single MSVC Rust binary (`opt-level = "z"`, `lto = "fat"`) without `out/renderer/` React/Tailwind payload. |

---

## 6. v3.0 Hybrid System Architecture Diagram

```mermaid
flowchart TB
    subgraph OS["Windows 10 / 11 OS Process Space"]
        subgraph NativeHost["Native Rust Process (aether-browser.exe)"]
            APP["aether-app (tao Event Loop, window_manager, window_subclass)"]
            SHELL["crates/aether-shell-native (ShellLayout, HitTest, ThemeTokens, DwmPolicy)"]
            D2D["Direct2D / DirectWrite / DirectComposition Visual Tree (120/144 FPS Chrome)"]
            DWM["compositor.rs (DWM Mica, Rounded Corners, Immersive Dark Mode)"]
            CORE["crates/aether-core (Storage, Hibernation, Omnibox, Models, Telemetry)"]
            SHIELD["crates/aether-shield (4-Engine adblock-rust, Scriptlets, Safe Browsing)"]
            TUNNEL["crates/aether-tunnel (DoH, Fast Access DPI, Embedded Arti/Tor)"]
            VAULT["crates/aether-vault (AES-256-GCM, scrypt, TOTP, Zeroize)"]
        end

        subgraph WebLayer["OS Edge WebView2 Sandboxed Content Processes (AppContainer)"]
            TAB1["Active Web Tab WebView2 (Profiles/persist:personal)"]
            TAB2["Work / Research WebView2 (Profiles/persist:work)"]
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

| Phase | Scope | Key Deliverables | Exit Gate |
| :--- | :--- | :--- | :--- |
| **Phase 3.0 (Foundation)** | Pure-Rust `crates/aether-shell-native` crate added to Cargo workspace | `ShellLayout`, `hit_test_shell`, `ShellThemeTokens` (Light/Dark/Paper/High-Contrast/Eco), `DwmCompositorSpec`, sub-ms benchmark harness. | `cargo test --workspace` & `cargo clippy --workspace --all-targets -- -D warnings` pass with zero regressions to v2.6.8. |
| **Phase 3.1 (Hybrid Chrome)** | Native Direct2D/DComp always-visible chrome behind feature/runtime switch; internal `aether://` pages on-demand | Native caption bar, horizontal/vertical tab strip, Omnibox input + autocomplete popup, window controls (`HTMAXBUTTON`), retire permanent `chrome_webview` & `cutouts.rs` `SetWindowRgn` for chrome overlays. | `< 150 ms` cold window visible, `0` cutout glitches, all existing `IPC_INVOKE` flows for internal pages green. |
| **Phase 3.2 (Fast-Path Pages)** | Native `NewTabPage` and `ErrorPage` | Zero-WebView2 new tab launch (`Ctrl+T`), native error/threat interstitials from `aether-shield`. | `Ctrl+T` renders `< 10 ms` with `0` new renderer PIDs. |
| **Phase 3.3 (Data & Perf Views)** | Native `HistoryPage`, `BookmarksPage`, `DownloadsPage`, `PerformancePage` | Virtualized Rust lists directly consuming `aether-core` storage & `telemetry.rs`. | Smooth `120/144 FPS` scrolling on 5,000-item history. |
| **Phase 3.4 (Vault & Settings)** | Native `SettingsPage` and `VaultPage`; full React bundle retirement | Native `aether-vault` unlock/TOTP/health UI + Settings sections; remove `chrome_webview` & `out/renderer/` from `aether-browser.exe`. | Binary drops to `~17–19 MB`, idle RAM `~80–120 MB`. |

### 7.2 Risks & Mitigations

| Risk | Severity | Mitigation |
| :--- | :---: | :--- |
| **WebView2 HWND vs. DirectComposition Z-order/input conflicts** when native popovers overlap a live WebView2 tab | High | Use `ICoreWebView2CompositionController` (visual hosting inside DirectComposition) or a dedicated layered DComp popup HWND owned by the top-level window rather than GDI `SetWindowRgn`; validate focus & IME input routing with automated Win32 tests. |
| **Omnibox IME / RTL / Complex Script editing parity** compared to Chromium `<input>` | High | Use Windows Text Services Framework (TSF) / DirectWrite `IDWriteTextLayout` or hosted native Win32 Edit/RichEdit control styled via Direct2D for CJK, Turkish (`İ`/`ı`/`ğ`/`ş`), and RTL caret/composition accuracy. |
| **5-Locale i18n & Theme Drift** between React `src/renderer/src/i18n/` and native Rust chrome | Medium | Share canonical locale JSON/keys (`TR`, `EN`, `DE`, `FR`, `ES`) and theme palette constants at build time via `build.rs` or `aether-core` codegen, verified by parity unit tests. |
| **Feature Regressions During Hybrid Migration** (e.g. `Settings`, `Vault`, `Tunnel` popovers) | Medium | Keep `chrome_webview` path behind a clean runtime/compile boundary through Phase 3.1 until automated UI/integration checks confirm parity; migrate heavy internal pages incrementally. |
| **Snap Layouts / Multi-Monitor DPI Scaling Bugs** | Medium | Centralize all DPI rounding in `aether-shell-native::layout` + `hit_test`, matching `window_subclass.rs` `GetDpiForWindow` and `FULLSCREEN_STATE` multi-monitor `rcMonitor` invariants. |

### 7.3 Acceptance Criteria Checklist (Milestone v3.0)
- [ ] **Workspace Integration (Phase 3.0):** `crates/aether-shell-native` compiles cleanly in `Cargo.toml` workspace; `cargo fmt --all -- --check`, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- [ ] **Layout & Hit-Test Parity:** `ShellLayout` produces exact `ChromeLayoutInsets` matching `aether-core::layout::{compute_single_bounds, compute_split_bounds}` across `Island`, `Spatial`, `Classic`, `Compact`, `Split`, `Zen`, and `Fullscreen` modes; `hit_test_shell` passes boundary tests for all 8 resize edges, `HTMAXBUTTON`, `HTCAPTION`, and interactive exclusions across `1.0x`, `1.25x`, `1.5x`, and `2.0x` DPI.
- [ ] **Theme & Accessibility Parity:** `ShellThemeTokens` implements `Light`, `Dark`, `Paper`, `Midnight`, `Nord`, `RosePine`, `Forest`, `HighContrast` (`>= 7:1` AAA contrast), and `Eco` reduced-motion (`backdrop_blur = false`, `transition_ms = 0`).
- [ ] **Sub-Millisecond Budget:** Frame benchmark harness verifies layout + hit-test + theme + DWM policy pass executes in `< 1 ms`.
- [ ] **Hybrid End-to-End (Phases 3.1–3.4):** Cold window visible `< 150 ms`, idle RAM `~80–120 MB`, `120/144 FPS` hardware transitions, `0` `SetWindowRgn` cutout glitches, and WebView2 tabs retain full `aether-shield`, `aether-tunnel`, `aether-vault`, and `TrySuspend()` behavior.

### 7.4 Explicit Out-of-Scope / Deferred Notice (Mandatory)
> [!IMPORTANT]
> **Windows Code Signing Certificate / Authenticode SmartScreen Signing is DEFERRED and OUT OF SCOPE** for Milestone v3.0 (consistent with v2.7 and v2.8 PRDs). No Authenticode signing pipeline, EV/OV certificate provisioning, or SmartScreen reputation automation is included in v3.0 deliverables or workspace code changes; existing `updater.rs` integrity remains anchored on `SHA256SUMS.txt` verification (`strictUpdateSignature`).
