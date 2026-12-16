# Aether Browser v2 — Performance & Resource Optimization Blueprint

**Version:** 2.9.2 (Native Rust + System WebView2 + EcoQoS + Condvar Ticker + GX+ Resource Limiters + 29-Context Aura Glass UI)  
**Measured E2E Baseline (`scripts/ui-e2e-gate.ps1` on `aether://newtab`, clean temp profile):** **19.71 MB** Release Binary · **66 files / 1.75 MB** Renderer Bundle · **~1.0–1.16 s** Cold Boot (**137.9 ms** Warm OS Cache) · **7 Processes** (**54.89 MB** Host WS / **433.74 MB** Total WS)

---

## 1. Measured Footprint & Honest Architecture Accounting

Aether v2 eliminates Electron completely (`electron`, `electron-vite`, `src/main/`, `src/preload/` purged) and compiles into a **19.71 MB** native Windows executable (`target/release/aether-browser.exe`) using:
- Workspace release profile (`Cargo.toml`): `opt-level = "z"`, `lto = "fat"`, `panic = "abort"`, `strip = "symbols"`, `codegen-units = 1`, paired with **`opt-level = 3`** for hot-path crates (`aether-shield`, `aether-tunnel`, `aether-core`, `adblock`, `serde_json`).
- Pure Vite 6 embedded bundle (`out/renderer/` via `rust-embed`): **66 files, 1.75 MB**.

### 1.1 Live Windows UI E2E Gate (`scripts/ui-e2e-gate.ps1`)
Measured on `aether://newtab` with a clean isolated temporary profile (6 s settle window, `8/8` Windows UI E2E checks passing):

| Metric | Measured v2.9.2 Value | Notes |
| :--- | :---: | :--- |
| **Release Binary (`aether-browser.exe`)** | **19.71 MB** | Single MSVC binary with embedded `out/renderer/` |
| **Renderer Bundle (`out/renderer/`)** | **66 files · 1.75 MB** | Pure Vite 6 split chunks (zero Electron) |
| **Cold Visible HWND Boot** | **~1.0–1.16 s** | Clean temp profile cold WebView2 initialization |
| **Warm OS Cache Boot** | **137.9 ms** | Subsequent launch with warm WebView2/OS cache |
| **Idle Process Count (`aether://newtab`)** | **7 processes** | `1` Rust host + `6` `msedgewebview2.exe` subprocesses |
| **Idle Host Working Set** | **54.89 MB** | Down from 64.32 MB in earlier v2 builds |
| **Idle Total Working Set** | **433.74 MB** (`475.74 MB` Private Bytes) | Down from 438.10 MB Total WS in earlier v2 builds |

### 1.2 Why Idle Total WS Is ~430–440 MB Today (and the Path to v3.0)
Today, idle Total Working Set on `aether://newtab` measures **433.74 MB** because Aether maintains **two separate WebView2 environments**:
1. **`persist:chrome`** (`window_manager.rs`): renders the React 19 + Tailwind Chrome UI (`aether-chrome://localhost`).
2. **`persist:personal`** (and other workspace `WebContext`s): renders web content tabs in AppContainer isolation.

Reaching the long-term **`< 500 ms` cold boot** and **`< 250 MB` idle RAM** ceilings requires **PRD-03 Phases 3.1–3.4**, which replace the `persist:chrome` React WebView2 with native Direct2D/DirectComposition rendering. Today, `crates/aether-shell-native` is at **Phase 3.0** (pure-Rust geometry, DWM policy, `WM_NCHITTEST` hit-testing, theme tokens, and frame-budget benchmark foundation only).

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

## 5. Network, Tunnel, Shield & Chromium Runtime Optimizations

### 5.1 4-Engine Shield, Fast Snapshot Verification & Off-Thread Recompilation
- **Pre-Download Blocking (`add_WebResourceRequested`):** Evaluating the 4-engine `adblock-rust` shield under a `RwLock` cancels ad, tracker, cryptominer, and third-party iframe requests *before* network bytes or V8 compilation occur.
- **Fast Warm Snapshot Metadata Verification & Off-Thread Recompilation:** `aether-shield` persists pre-compiled `adblock-rust` binary snapshots (`snapshot.rs`) with fast metadata verification on warm startup, and runs remote/custom filter list updates and engine recompilation off the UI thread (`lib.rs`, `updater.rs`).

### 5.2 Persistent DoH Connection Pool & 64 KiB Tunnel Relay Buffers
- **`DohConnPool` (`crates/aether-tunnel/src/doh.rs`):** Maintains a persistent HTTP/1.1 keep-alive TLS connection pool (**max 4 idle streams per endpoint**, **45 s TTL**), eliminating repeated TCP+TLS handshakes on DoH lookups.
- **64 KiB Proxy Relay Buffers (`crates/aether-tunnel/src/proxy.rs`):** HTTP/CONNECT relaying uses 64 KiB stream buffers with `flush_per_chunk` enabled strictly for Tor `DataStream` (avoiding unnecessary syscall flushes on raw `TcpStream` relays).

### 5.3 WebView2 Process Isolation & Native Occlusion Tuning
- **Offline Chrome UI Bloat Stripping (`window_manager.rs`):** The `persist:chrome` WebView2 strips unnecessary Edge cloud/SmartScreen/WebOOUI/Privacy Sandbox bloat since it loads only local embedded `aether-chrome://localhost` assets.
- **Native Occlusion & Opt-In Site Isolation (`theme_eco.rs`):** Native Chromium **`CalculateNativeWinOcclusion`** is restored (not disabled), allowing Windows/Chromium to occlude hidden windows automatically. **`StrictOriginIsolation`** is opt-in (`false` by default) to avoid multiplying renderer process counts for average multi-tab workloads.

---

## 6. Storage I/O & Honest Aether-Scoped Telemetry

### 6.1 Debounced Async Storage & O(1) History (`crates/aether-core/src/storage/`)
- All JSON mutations enqueue onto a dedicated **`aether-storage-writer`** background thread that coalesces rapid writes over a **250 ms** debounce window and commits atomically (`*.tmp` → `rename`).
- **`record_history()`** uses an **O(1) indexed** lookup/update path (avoiding O(N) scans across up to 5,000 history entries), and `import_bookmarks_html()` batches imports into a single write.
- Explicit `flush()` on clean exit guarantees zero data loss and clears `session.active`.

### 6.2 Aether-Scoped Telemetry & Honest Metrics (`telemetry_worker.rs`, `telemetry.rs`)
- Telemetry runs on a single shared background thread (`aether-telemetry`) coalescing per-window jobs and pushing snapshots only when Performance UI or RAM-limiter consumers require them (`should_collect_telemetry`).
- **Zero Global Process Bleed:** Uses WebView2's `ICoreWebView2Environment8::GetProcessInfos` (`process_info.rs`) + parent-PID-tree attribution (`process_attribution.rs`) to refresh **only** Aether's host PID and its own child WebView2 processes.
- **Honest GPU & Savings Reporting:**
  - Reported **GPU %** reflects Chromium **`--type=gpu-process` CPU usage** (not hardware DXGI shader or VRAM utilization).
  - Memory and CPU savings counters are explicitly presented in the UI as estimates (**`Est. RAM Saved`**).

---

## 7. Aura Glass + Eco 29-Context Chrome UI & Protocol Favicon Cache (`src/renderer/`)

- **`aether-chrome://localhost/favicon/<hash>` LRU Protocol Cache (`assets.rs`):** Incoming `data:image/...;base64,...` favicons are decoded once into a bounded **256-entry LRU cache** keyed by SHA-256 hash and served over `aether-chrome://localhost/favicon/<sha256>`. This eliminates large base64 strings from `event:tabs-updated` JSON payloads.
- **`TabMetricsContext` Decoupling (`event:tab-metrics-updated`):** Per-tab CPU/RAM metrics stream over `event:tab-metrics-updated` directly into **`TabMetricsContext`** (`contexts.ts`), decoupling periodic telemetry ticks from `TabsCoreContext` and eliminating 9-component chrome re-render storms.
- **29 Granular Split React Contexts + Conditional Lazy Mounting:** High-frequency slices (`MetricsContext`, `TabMetricsContext`, `ShieldStatsContext`, `StatusBarContext`, `FocusTimerContext`, `ToastListContext`, `OmniboxOverlayContext`, `CutoutVersionContext`) are isolated from `SettingsCoreContext`, `TabsCoreContext`, `TabsRefContext`, `OverlayCoreContext`, `TunnelContext`, and `AppUpdateContext`, and all floating popovers/modals mount lazily only when open.
- **Eco Motion Discipline (`index.css`):** `Eco` keeps 120Hz micro-transitions active; **`.eco-reduced-motion`** and `backdrop-filter: none !important` are reserved strictly for **`Ultra-Eco`**, `.high-contrast`, and `@media (prefers-reduced-motion: reduce)`.
- **Win32 Cutout Region Clipping (`window:set-overlay-cutouts`):** `OverlayCutoutSync` (`App.tsx`) batches `[data-aether-cutout="true"]` rects to `webview2_hooks/cutouts.rs` (`SetWindowRgn` + `RGN_DIFF` + 512-entry `RegionSignatureCache`), rendering popovers/dropdowns cleanly over live 60 FPS video without hiding child WebViews.
