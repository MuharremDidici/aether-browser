# Aether Browser — Performance & Resource Optimization Blueprint

**Version:** 3.0.0 (Dual-Mode Native D2D Shell + Aura WebView2 · Waves 5–8 Verified)  
**Verified Release Binary (`target/release/aether-browser.exe`):** **21.03 MB (`22,049,792` bytes)** · `SHA-256: 5B06545A79E2891E2AE423A15D6C1FAFBB700A2E0CB2DAB71E208FD742A147CA`  
**Live Windows 11 Dual-Mode Measurements:**
- **Mode A (`aura-webview`, 8/8 UI E2E Gate PASS, `out/ui-e2e-report.json`):** Visible HWND `8784986` · **1081.7 ms** Cold Boot (`<= 2500 ms` budget) · **7** Processes (`<= 10`) · **56.3 MB** Host WS (`<= 75 MB`) · **446.9 MB** Total WS (`<= 475 MB`) · **396.6 MB** Total Private
- **Mode B (`--native-shell` / `shellEngine: "native-d2d"`):** Visible HWND `5245546` (`1334x848`) · **457.6 ms** Cold Boot (**2.36x faster**) · **1** Process (`aether-browser.exe` only) · **82.0 MB** Host / Total WS (**81.7% lower RAM**) · **85.83 MB** Total Private (**78.4% lower**)

---

## 1. Measured Dual-Mode Footprint & Architecture Accounting

Aether eliminates Electron completely (`electron`, `electron-vite`, `src/main/`, `src/preload/` purged) and compiles into a **21.03 MB (`22,049,792` bytes)** native Windows executable (`target/release/aether-browser.exe`) using:
- Workspace release profile (`Cargo.toml`): `opt-level = "z"`, `lto = "fat"`, `panic = "abort"`, `strip = "symbols"`, `codegen-units = 1`, paired with **`opt-level = 3`** for hot-path crates (`aether-shield`, `aether-tunnel`, `aether-core`, `adblock`, `serde_json`).
- Pure Vite 6 embedded bundle (`out/renderer/` via `rust-embed`, zero Electron deps) for Mode A (`aura-webview`) and on-demand internal views.

### 1.1 Live Windows 11 Dual-Mode Verification (`aura-webview` vs. `native-d2d`)

| Metric | Mode A — `aura-webview` (`8/8` UI E2E Gate PASS) | Mode B — `--native-shell` / `native-d2d` (D2D + DWrite + D3D11 + DComp) | Delta / Notes |
| :--- | :---: | :---: | :--- |
| **Release Binary (`aether-browser.exe`)** | **21.03 MB** (`22,049,792` bytes) | **21.03 MB** (`22,049,792` bytes) | Single MSVC binary (`SHA-256: 5B06545A79E2891E2AE423A15D6C1FAFBB700A2E0CB2DAB71E208FD742A147CA`) |
| **Visible HWND** | `8784986` | `5245546` (`1334x848`) | Verified on Windows 11 with zero host profile pollution |
| **Cold Visible HWND Boot** | **1081.7 ms** (`<= 2500 ms` budget) | **457.6 ms** | **2.36x faster** cold boot in `--native-shell` |
| **Process Count** | **7 processes** (`<= 10`) | **1 process** (`aether-browser.exe` only) | Zero Chrome/NTP WebView2 processes in Mode B |
| **Host Working Set** | **56.3 MB** (`<= 75 MB`) | **82.0 MB** (entire app) | Mode B runs host + D2D + D3D11 + DComp in one process |
| **Total Working Set** | **446.9 MB** (`<= 475 MB`) | **82.0 MB** | **81.7% lower RAM** vs. `446.9 MB` |
| **Total Private Bytes** | **396.6 MB** | **85.83 MB** | **78.4% lower** vs. `396.6 MB` |
| **Interactive & Lifecycle Checks** | Maximize/restore, resize (`1528x960`), sidebar (`360.8 px`), clean teardown (`exitCode=0`) — **8/8 PASS** (`out/ui-e2e-report.json`) | Clean graceful `WM_CLOSE` teardown (`exitCode=0`), zero host profile pollution | Both modes verified clean on exit |

### 1.2 Why Dual-Mode Exists & How `SharedTabEnvManager` Minimizes WebView2 Overhead
1. **Mode A (`aura-webview`, Default):** Maintains `persist:chrome` for the Aura Glass React 19 Chrome UI alongside **`SharedTabEnvManager`** for web content tabs, keeping Total WS at **446.9 MB** across **7 processes** while delivering the full web-rendered Chrome experience (`ExtensionsPage`, `ProfileSwitcherPopover`, docked `SidebarAppWebView`, `aether-mica`).
2. **Mode B (`--native-shell` / `shellEngine: "native-d2d"`):** Renders the Chrome shell via **Direct2D + DirectWrite + D3D11 + DirectComposition** (`crates/aether-shell-native`), eliminating Chrome/NTP WebView2 processes on startup to achieve **457.6 ms** cold boot, **1 process**, **82.0 MB** Total WS, and **85.83 MB** Total Private.
3. **`SharedTabEnvManager` Environment Pooling:** Instead of spawning a separate WebView2 environment per workspace, `SharedTabEnvManager` uses `ICoreWebView2Environment10::CreateCoreWebView2ControllerOptions` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`) over a **single shared Direct HTTP/3 QUIC environment (`--enable-quic`)** and a **lazy Tunneled environment** with live migration and lazy spare pre-warming.

---

## 2. Event-Driven `Condvar` Governance, EcoQoS & Two-Tier Tab Lifecycle

Orchestrated by `crates/aether-app/src/main.rs`, `app_runtime.rs`, `crates/aether-core/src/hibernation.rs`, `crates/aether-app/src/browser/tab_suspension.rs`, and `crates/aether-app/src/limiter.rs`:

### 2.1 Adaptive `Condvar` Background Ticker (Zero 4 Hz Busy Polling)
Instead of waking on a fixed 250 ms (`4 Hz`) timer, the background governance ticker (`main.rs` / `app_runtime.rs`) sleeps on an event-driven **`Condvar`** (`ticker_wake` / `notify_ticker_pair`) and computes adaptive wait durations:
- **120 ms** when state is dirty (`dirty == true`), coalescing rapid UI/tab updates.
- **2 s** when active Performance telemetry UI consumers are open (`telemetry_active == true`).
- **20 s** when background tabs are present and idle.
- **60 s** when only a single active tab is open and idle.

### 2.2 Tier 1 — Smart Delayed OS Suspension (`ICoreWebView2_3::TrySuspend()`) + EcoQoS + CDP GC
- **Selection (`select_tabs_to_suspend`):** Suspends hidden background tabs once `now - tab.last_active_at >= policy.try_suspend_delay_secs * 1000` **and** `policy.throttle_background_tabs == true`:
  - **`Balanced`:** `30 s`
  - **`Eco` (Default):** `10 s`
  - **`Ultra-Eco`:** `5 s`
  - **`Performance`:** Disabled (`0`, throttling off)
- **Strict Protections (Never Suspended):** Active tab, either pane of an active Split View, pinned tabs (`tab.is_pinned`), audible or PiP tabs (`tab.is_audible` / `tab.is_pip`), loading tabs (`tab.is_loading`), already suspended/hibernated tabs, internal `aether://` pages, and `about:blank`.
- **Windows EcoQoS (`limiter.rs`):** Background and suspended tab renderer processes receive real Windows **EcoQoS** via `SetProcessInformation` (`ProcessPowerThrottling` ExecutionSpeed) paired with **`BELOW_NORMAL_PRIORITY_CLASS`** (restored to normal QoS on tab activation).
- **Safe PID-Filtered Working-Set Trimming & CDP GC:** `schedule_background_trim` invokes `limiter::trim_process_memory_filtered` strictly on non-visible background renderer PIDs (5 s cooldown), and `aggressiveGc` invokes CDP **`HeapProfiler.collectGarbage`** (`webview2_hooks/cdp.rs`, `ipc_data.rs`) on background tabs before/during suspension.

### 2.3 Tier 2 — Full Tab Hibernation (Complete WebView Destruction)
- **Trigger:** When a background tab remains idle past `policy.hibernate_after_minutes`, when the **RAM Hard Limit** selects heaviest idle tabs (`select_tabs_for_ram_limit`), or on manual **Hibernate / Hibernate All Inactive (`Ctrl+Shift+E`)**.
- **Mechanism:** Destroys the child `ICoreWebView2Controller` completely, terminating its OS renderer process and reclaiming **100%** of its renderer RAM (**0 MB renderer RAM**; only lightweight tab metadata remains in Rust). Clicking the tab recreates a fresh child WebView2 in its workspace container (`Profiles/<partition>/`).

---

## 3. Eco Mode Profiles (`crates/aether-core/src/models/telemetry.rs` & `src/shared/constants.ts`)

Switchable live from the Toolbar Eco Popover, Command Palette (`Ctrl+K`), Settings, or Performance Page:

| Parameter | `Performance` | `Balanced` | `Eco` *(Default)* | `Ultra-Eco` |
| :--- | :---: | :---: | :---: | :---: |
| **`trySuspendDelaySecs` (`TrySuspend`)** | Disabled (`0`) | `30 sec` | `10 sec` | `5 sec` |
| **`hibernateAfterMinutes`** | Disabled (`0` min) | `15 min` | `5 min` | `2 min` |
| **`throttleBackgroundTabs`** | `false` | `true` | `true` | `true` |
| **`backgroundFrameRate`** | `60 FPS` | `15 FPS` | `5 FPS` | `1 FPS` |
| **`memoryTrimEnabled` (`EmptyWorkingSet`)** | `false` | `true` | `true` | `true` |
| **`memoryUsageTargetLow` (`SetMemoryUsageTargetLevel`)** | `false` | `false` | `true` | `true` |
| **`aggressiveGc` (CDP `HeapProfiler.collectGarbage`)** | `false` | `false` | `true` | `true` |
| **`blockHeavyMedia`** | `false` | `false` | `false` | `true` |
| **`suspendAudiolessBackgroundMedia`** | `false` | `true` | `true` | `true` |
| **Chrome UI Motion Discipline (`reduceMotion`)** | Smooth 120Hz transitions | Smooth 120Hz transitions | **Animations kept active** (`reduceMotion: false`) | **Motion-kill** (`.eco-reduced-motion` + `backdrop-filter: none`, shared with `prefers-reduced-motion`) |

---

## 4. Opera GX+ Active Resource Limiters (`crates/aether-app/src/limiter.rs` & CDP)

Configurable live in both `EcoPopover` and `PerformancePage` (`perf:update-limiter`):

| Limiter | OS / Engine Mechanism | Behavior |
| :--- | :--- | :--- |
| **CPU Limiter** (`10%–100%`) | Win32 **Job Object** (`CreateJobObjectW` + `JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP`) | Assigns the browser host process into a Windows Job Object enforcing a hard kernel CPU rate cap (`percent * 100` basis points). |
| **RAM Limiter** (`256–16,384 MB` + Hard Limit) | Win32 **`K32EmptyWorkingSet`** (PID-filtered) + WebView2 **`SetMemoryUsageTargetLevel(LOW)`** + `select_tabs_for_ram_limit()` | Trims working sets across tracked Aether + WebView2 PIDs when memory approaches the cap; when **Hard Limit** is enabled, automatically hibernates the heaviest idle background tabs until total RAM drops under budget. |
| **Network Limiter** (Download / Upload KB/s) | WebView2 CDP **`Network.emulateNetworkConditions`** (`apply_network_throttle_cdp`) | Throttles download and upload throughput (`0` = unlimited) directly inside WebView2's Chromium network stack without OS proxy hacks. |
| **One-Click Trim Memory** (`perf:trim-memory`) | `limiter::trim_process_memory_filtered` | Immediately trims working sets across tracked Aether & child processes and reports freed MB back to the UI. |
| **End Tab Process** (`perf:kill-tab`) | Controller close / hibernate | Immediately releases a misbehaving tab's renderer process from the Task Manager table. |

---

## 5. Network, Tunnel, Shield & WebView2 Pooling Optimizations

### 5.1 4-Engine Shield, Single-Pass `evaluate_network_request_fast` & Snapshot Cache
- **Pre-Download Blocking (`add_WebResourceRequested`):** Evaluating the 4-engine `adblock-rust` shield under a `RwLock` via single-pass **`ShieldEngine::evaluate_network_request_fast`** cancels ad, tracker, cryptominer, and third-party iframe requests *before* network bytes or V8 compilation occur.
- **Fast Warm Snapshot Metadata Verification & Off-Thread Recompilation:** `aether-shield` persists pre-compiled `adblock-rust` binary snapshots (`snapshot.rs`) with fast metadata verification on warm startup, and runs remote/custom filter list updates and engine recompilation off the UI thread (`lib.rs`, `updater.rs`).

### 5.2 Lazy 0-Thread `TunnelManager`, Persistent `DohConnPool` & 64 KiB Relay Buffers
- **Lazy 0-Thread Startup (`TunnelManager::start_lazy_off_with_preferred_port`):** When Tunnel mode is `Off`, Aether spawns **zero** background proxy or Tor threads on launch.
- **`DohConnPool` (`crates/aether-tunnel/src/doh.rs`):** Maintains a persistent HTTP/1.1 keep-alive TLS connection pool (**max 4 idle streams per endpoint**, **45 s TTL**), eliminating repeated TCP+TLS handshakes on DoH lookups.
- **64 KiB Proxy Relay Buffers (`crates/aether-tunnel/src/proxy.rs`):** HTTP/CONNECT relaying uses 64 KiB stream buffers with `flush_per_chunk` enabled strictly for Tor `DataStream` (avoiding unnecessary syscall flushes on raw `TcpStream` relays).

### 5.3 `SharedTabEnvManager` HTTP/3 QUIC Pooling & Native Occlusion Tuning
- **Shared Direct HTTP/3 QUIC Environment (`--enable-quic`) + Lazy Tunneled Env:** `SharedTabEnvManager` pools workspaces into a single Direct HTTP/3 QUIC WebView2 environment via `ICoreWebView2Environment10::CreateCoreWebView2ControllerOptions` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`), initializing the Tunneled environment lazily only when needed (with live migration and lazy spare pre-warming).
- **Offline Chrome UI Bloat Stripping (`window_manager.rs`):** In Mode A (`aura-webview`), the `persist:chrome` WebView2 strips unnecessary Edge cloud/SmartScreen/WebOOUI/Privacy Sandbox bloat since it loads only local embedded `aether-chrome://localhost` assets.
- **Native Occlusion & Opt-In Site Isolation (`theme_eco.rs`):** Native Chromium **`CalculateNativeWinOcclusion`** is restored (not disabled), allowing Windows/Chromium to occlude hidden windows automatically. **`StrictOriginIsolation`** is opt-in (`false` by default) to avoid multiplying renderer process counts for average multi-tab workloads.

---

## 6. Storage I/O & Real DXGI/PDH + Aether-Scoped Telemetry

### 6.1 Debounced Async Storage & O(1) History (`crates/aether-core/src/storage/`)
- All JSON mutations enqueue onto a dedicated **`aether-storage-writer`** background thread that coalesces rapid writes over a **250 ms** debounce window and commits atomically (`*.tmp` → `rename`).
- **`record_history()`** uses an **O(1) indexed** lookup/update path (avoiding O(N) scans across up to 5,000 history entries), and `import_bookmarks_html()` batches imports into a single write.
- Explicit `flush()` on clean exit guarantees zero data loss and clears `session.active`.

### 6.2 Real DXGI VRAM, PDH GPU Engine % & Aether-Scoped Telemetry (`telemetry_worker.rs`, `telemetry.rs`)
- Telemetry runs on a single shared background thread (`aether-telemetry`) coalescing per-window jobs and pushing snapshots only when Performance UI or RAM-limiter consumers require them (`should_collect_telemetry`).
- **Zero Global Process Bleed:** Uses WebView2's `ICoreWebView2Environment8::GetProcessInfos` (`process_info.rs`) + parent-PID-tree attribution (`process_attribution.rs`) to refresh **only** Aether's host PID and its own child WebView2 processes.
- **Real Windows DXGI + PDH GPU Telemetry & Honest Savings Reporting:**
  - `telemetry.rs` queries real Windows **DXGI (`IDXGIAdapter3::QueryVideoMemoryInfo`)** for GPU VRAM usage, **PDH GPU engine `%`** telemetry, and the **GPU adapter name**, reported alongside Chromium **`--type=gpu-process` CPU usage** in `PerformancePage.tsx`.
  - Memory and CPU savings counters remain explicitly presented in the UI as estimates (**`Est. RAM Saved`**).

---

## 7. Aura Glass + Hardware DWM Mica UI & Protocol Caches (`src/renderer/`)

- **`aether-chrome://localhost/favicon/<hash>` & `/thumb/<tab_id>` LRU Protocol Caches (`assets.rs`):** Incoming `data:image/...;base64,...` favicons are decoded once into a bounded **256-entry LRU cache** keyed by SHA-256 hash (`/favicon/<sha256>`), while `CapturePreview` live PNG tab thumbnails stream via `aether-chrome://localhost/thumb/<tab_id>` from a bounded **24-entry / 6 MB LRU** cache—eliminating base64 IPC payload churn.
- **Hardware Windows 11 DWM Mica Backdrop (`html.aether-mica`):** Uses native Windows 11 DWM Mica composition (`applyMicaBackdrop` / `index.css`) with **zero `backdrop-filter: blur`** and **0 `transition-all` / `transition-[width]` animations**, preventing layout-thrashing compositor stalls.
- **`TabMetricsContext` Decoupling (`event:tab-metrics-updated`):** Per-tab CPU/RAM metrics stream over `event:tab-metrics-updated` directly into **`TabMetricsContext`** (`contexts.ts`), decoupling periodic telemetry ticks from `TabsCoreContext` and eliminating chrome re-render storms.
- **Granular Split React Contexts + Conditional Lazy Mounting:** High-frequency slices (`MetricsContext`, `TabMetricsContext`, `ShieldStatsContext`, `StatusBarContext`, `FocusTimerContext`, `ToastListContext`, `OmniboxOverlayContext`, `CutoutVersionContext`) are isolated from `SettingsCoreContext`, `TabsCoreContext`, `TabsRefContext`, `OverlayCoreContext`, `TunnelContext`, and `AppUpdateContext`, and all floating popovers/modals mount lazily only when open.
- **Eco Motion Discipline (`index.css`):** `Eco` keeps smooth micro-transitions active; **`.eco-reduced-motion`** and `backdrop-filter: none !important` are reserved strictly for **`Ultra-Eco`**, `.high-contrast`, and `@media (prefers-reduced-motion: reduce)`.
- **Win32 Cutout Region Clipping (`window:set-overlay-cutouts`) & Docked Sidebar (`260..=640` px):** `OverlayCutoutSync` (`App.tsx`) batches `[data-aether-cutout="true"]` rects (plus docked `SidebarAppWebView` insets) to `webview2_hooks/cutouts.rs` (`SetWindowRgn` + `RGN_DIFF` + 512-entry `RegionSignatureCache`), rendering popovers/dropdowns cleanly over live 60 FPS video without hiding child WebViews.
