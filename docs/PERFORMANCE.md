# Aether Browser — Performance & Resource Optimization Blueprint

**Version:** 4.6.2 (Historical Single-Engine Profiling Baseline from v3.1.0 + v4.6.2 Architecture Alignment)  
> **Note:** The live Windows 11 measurements below (`21.27 MB` binary, `618.3 ms` HWND, `S1`/`S2`/`S3` rows) are **historical v3.1.0 profiling baselines** recorded prior to v4.x Arti Tor / Vault v4 / Pilot expansions. Do not treat them as fresh v4.6.2 benchmark outputs until re-measured.  
**Verified Release Binary (`target/release/aether-browser.exe`):** **21.27 MB (`22,298,112` bytes)** · `http = "1"` + `tao` + `webview2-com`  
**Live Windows 11 Single-Engine Measurements (`protectedPathsUntouched: true`, `exitCode: 0`):**
- **Idle NTP (UI E2E Gate 8/8 PASS, `out/ui-e2e-report.json`):** Visible HWND `5505180` in **618.3 ms** (`<= 2500 ms` budget) · **7** Processes (`<= 10`) · **55.54 MB** Host WS (`<= 75 MB`) · **445.43 MB** Total WS (`<= 475 MB`) · **448.44 MB** Total Private (`S1-warm`: **391.04 MB** Total WS / **243.13 MB** Private; `S1-cold`: **418.69 MB** Total WS / **303.69 MB** Private) · Clean teardown (`leftovers=0`, `profileLockReleased=true`, `sessionActiveRemoved=true`, `exitCode=0`)
- **Active `example.com` (`S2-example`):** **8** Processes (down from `13`, **-38.5%**) · **483.78 MB** Total WS (**-302.80 MB / -38.5%** vs. dual-env `786.58 MB`) · **281.20 MB** Private (**-250.82 MB / -47.1%** vs. dual-env `532.02 MB`)
- **Active `wikipedia.org` (`S3-wikipedia`):** **8** Processes (down from `13`, **-38.5%**) · **575.21 MB** Total WS (**-327.49 MB / -36.3%** vs. dual-env `902.70 MB`) · **350.96 MB** Private (**-280.57 MB / -44.4%** vs. dual-env `631.53 MB`)

---

## 1. Measured Single-Engine Footprint & Architecture Accounting

Aether eliminates Electron completely (`electron`, `electron-vite`, `src/main/`, `src/preload/` purged) and consolidates Chrome + Tab WebView2 environments onto `tao` + `http = "1"` + `webview2-com`, compiling into a **21.27 MB (`22,298,112` bytes)** native Windows executable (`target/release/aether-browser.exe`) using:
- Workspace release profile (`Cargo.toml`): `opt-level = "z"`, `lto = "fat"`, `panic = "abort"`, `strip = "symbols"`, `codegen-units = 1`, paired with **`opt-level = 3`** for hot-path crates (`aether-shield`, `aether-tunnel`, `aether-core`, `adblock`, `serde_json`).
- Pure Vite 6 embedded bundle (`out/renderer/` via `rust-embed`, configured with `rollupOptions.output.manualChunks` in `vite.config.ts` to split `react-vendor`, `icons-vendor`, and per-locale `i18n-<locale>` chunks; `pnpm run build`: `0` warnings — `index-CCgsD_Q5.js` `498.35 kB` / `141.43 kB` gzip, `icons-vendor-DDzDAjf1.js` `78.63 kB` / `14.95 kB` gzip, `react-vendor-Bi39gKLN.js` `223.62 kB` / `69.42 kB` gzip, `index-ClOB4VYn.css` `158.95 kB` / `24.39 kB` gzip).

### 1.1 Live Windows 11 Single-Engine Verification (vs. Legacy Dual-Env Baseline)

| Workload | Legacy Dual-Env Baseline | Single-Engine Aura Shell (Verified) | Delta / Notes |
| :--- | :---: | :---: | :--- |
| **Idle NTP (`S1` / UI E2E Gate)** | `7` procs · `432.99 MB` Total WS (`A1-cold`) | **618.3 ms** cold visible HWND (`5505180`) · **7 procs** · **55.54 MB** Host WS · **445.43 MB** Total WS (`S1-warm`: **391.04 MB** WS / **243.13 MB** Private; `S1-cold`: **418.69 MB** WS / **303.69 MB** Private) | **8/8 UI E2E Gate PASS** (`1336x849` / `2576x1393` maximize-restore, `361px` sidebar, `leftovers=0`, `profileLockReleased=true`, `exitCode=0`) |
| **Active `example.com` (`S2-example`)** | `13` procs · `786.58 MB` Total WS · `532.02 MB` Private (`A2-example`) | **8 procs** · **483.78 MB** Total WS · **281.20 MB** Private (`137.8 ms` boot) | **-38.5%** processes · **-302.80 MB (-38.5%)** Total WS · **-250.82 MB (-47.1%)** Private · `exitCode=0` |
| **Active `wikipedia.org` (`S3-wikipedia`)** | `13` procs · `902.70 MB` Total WS · `631.53 MB` Private (`A3-wikipedia`) | **8 procs** · **575.21 MB** Total WS · **350.96 MB** Private (`137.9 ms` boot) | **-38.5%** processes · **-327.49 MB (-36.3%)** Total WS · **-280.57 MB (-44.4%)** Private · `exitCode=0` |

### 1.2 How `SharedTabEnvManager` Unifies Chrome & Web Tabs in One `direct_env`
1. **Single-Engine `direct_env` Unification:** `SharedTabEnvManager` hosts `chrome_webview` (`SetProfileName("aether-chrome")`, with the `aether-chrome://` custom scheme registered **only** on `direct_env`) alongside user web tabs inside one shared WebView2 browser/GPU/network/storage process tree—eliminating the duplicate `browser`, `gpu`, `network`, `storage`, and `crashpad` processes previously spawned by a separate Chrome WebView2 environment (**13 → 8** processes on active pages, **-38.5%**).
2. **Non-Destructive Profile Continuity & Unified UDF:** `resolve_shared_tab_storage_layout` reuses existing v2.6.8 `WebView2Profile` data in-place (mapping `ws-default` to WebView2's `Default` profile) or `Profiles/shared-tabs/direct` (`SetProfileName("ws-<id>")` + `SetIsInPrivateModeEnabled`), unifying Direct (`--enable-quic`) and lazy Tunneled modes over a shared UDF with `BrowserProcessExited` flush waits (`DEFAULT_ENV_SHUTDOWN_TIMEOUT`, `2500 ms`).
3. **Pure-Rust Win32 Frame & DWM Compositor (`crates/aether-shell-native`):** Provides `WM_NCHITTEST` / Snap Layouts, deterministic shell geometry, and DWM Mica / Rounded Corners (`Win32DwmCompositor`, `DwmWindowPolicy`) with zero Direct2D/D3D11 chrome renderer overhead.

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
- **Mechanism:** Destroys the child `ICoreWebView2Controller` completely, terminating its OS renderer process and reclaiming **100%** of its renderer RAM (**0 MB renderer RAM**; only lightweight tab metadata remains in Rust). Clicking the tab recreates a fresh child WebView2 in its `SharedTabEnvManager` workspace profile (`WebView2Profile` or `Profiles/shared-tabs/direct`).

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
| **Chrome UI Motion Discipline (`reduceMotion`)** | Smooth 120Hz transitions | Smooth 120Hz transitions | **Animations kept active** (`reduceMotion: false`) | **Motion-kill** (`hardwareAcceleration: true`, `trySuspendDelaySecs: 5`, `reduceMotion: true`, `.eco-reduced-motion` + `backdrop-filter: none`, shared with `prefers-reduced-motion`) |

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

### 5.1 2-Engine Shield + Rule Hash Sets, Single-Pass `evaluate_network_request_fast` & Snapshot Cache
- **Pre-Download Blocking (`add_WebResourceRequested`):** Evaluating the **2 `adblock::Engine` instances** (`content_engine` + `malware_engine`) paired with **`tracker_rule_hashes` / `annoyance_rule_hashes`** under a `RwLock` via single-pass **`ShieldEngine::evaluate_network_request_fast`** cancels ad, tracker, cryptominer, and third-party iframe requests *before* network bytes or V8 compilation occur.
- **Fast Warm Snapshot Metadata Verification & Off-Thread Recompilation:** `aether-shield` persists pre-compiled `adblock-rust` binary snapshots (`snapshot.rs`) with fast metadata verification on warm startup, and runs remote/custom filter list updates and engine recompilation off the UI thread (`lib.rs`, `updater.rs`).

### 5.2 Lazy 0-Thread `TunnelManager`, Persistent `DohConnPool` & 64 KiB Relay Buffers
- **Lazy 0-Thread Startup (`TunnelManager::start_lazy_off_with_preferred_port`):** When Tunnel mode is `Off`, Aether spawns **zero** background proxy or Tor threads on launch.
- **`DohConnPool` (`crates/aether-tunnel/src/doh.rs`):** Maintains a persistent HTTP/1.1 keep-alive TLS connection pool (**max 4 idle streams per endpoint**, **45 s TTL**), eliminating repeated TCP+TLS handshakes on DoH lookups.
- **64 KiB Proxy Relay Buffers (`crates/aether-tunnel/src/proxy.rs`):** HTTP/CONNECT relaying uses 64 KiB stream buffers with `flush_per_chunk` enabled strictly for Tor `DataStream` (avoiding unnecessary syscall flushes on raw `TcpStream` relays).

### 5.3 `SharedTabEnvManager` HTTP/3 QUIC Pooling, Teardown Flush & Native Occlusion Tuning
- **Shared Direct HTTP/3 QUIC Environment (`--enable-quic`) + Lazy Tunneled Env:** `SharedTabEnvManager` hosts `chrome_webview` (`SetProfileName("aether-chrome")`) and workspace tabs (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`) inside a single unified `direct_env`, initializing `tunneled_env` lazily only when needed (with live migration, lazy spare pre-warming, and `BrowserProcessExited` flush wait via `DEFAULT_ENV_SHUTDOWN_TIMEOUT` + bounded `MAX_PUMP_MSGS_PER_SLICE = 64` to avoid nested `WM_PAINT` teardown livelocks).
- **Chrome UI Process & Reputation Exemption (`env_manager.rs`, `browser/mod.rs`, `process_attribution.rs`):** `chrome_webview` disables SmartScreen reputation checks (`ICoreWebView2Settings8::SetIsReputationCheckingRequired(false)`) since it serves only embedded `aether-chrome://localhost` assets. `filter_chrome_process_pids` protects shared non-renderer processes and `aether-chrome` renderers from Eco trimming without excluding web tab renderers, and `is_chrome_ui_renderer` excludes Chrome UI renderers from per-tab attribution.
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

## 7. Quiet Native Craft v3.1 + Hardware DWM Mica UI & Protocol Caches (`src/renderer/`)

- **`aether-chrome://localhost/favicon/<hash>` & `/thumb/<tab_id>` LRU Protocol Caches (`assets.rs`):** Incoming `data:image/...;base64,...` favicons are decoded once into a bounded **256-entry LRU cache** keyed by SHA-256 hash (`/favicon/<sha256>`), while `CapturePreview` live PNG tab thumbnails stream via `aether-chrome://localhost/thumb/<tab_id>` from a bounded **24-entry / 6 MB LRU** cache—eliminating base64 IPC payload churn.
- **Instant-Paint Boot Script & Hardware Windows 11 DWM Mica Backdrop (`env_manager.rs`, `html.aether-mica`):** `build_chrome_boot_script` injects `data-theme`, `html.aether-mica`, `.dark`/`.theme-*`, `.eco-reduced-motion`, `--aether-accent` (`'cobalt'` default), and `window.__AETHER_BOOT__` via `AddScriptToExecuteOnDocumentCreated` before first paint, paired with native Windows 11 DWM Mica composition (`Win32DwmCompositor`, `DwmWindowPolicy`), **zero `backdrop-filter: blur`**, and **0 `transition-all` / `transition-[width]` animations** (enforced by `tests/v31-quiet-native-craft.test.tsx`).
- **`TabMetricsContext` Decoupling (`event:tab-metrics-updated`):** Per-tab CPU/RAM metrics stream over `event:tab-metrics-updated` directly into **`TabMetricsContext`** (`contexts.ts`), decoupling periodic telemetry ticks from `TabsCoreContext` and eliminating chrome re-render storms.
- **Granular Split React Contexts + Conditional Lazy Mounting:** High-frequency slices (`MetricsContext`, `TabMetricsContext`, `ShieldStatsContext`, `StatusBarContext`, `FocusTimerContext`, `ToastListContext`, `OmniboxOverlayContext`, `CutoutVersionContext`) are isolated from `SettingsCoreContext`, `TabsCoreContext`, `TabsRefContext`, `OverlayCoreContext`, `TunnelContext`, and `AppUpdateContext`, and all floating popovers/modals mount lazily only when open.
- **Eco Motion Discipline (`index.css`):** `Eco` keeps smooth micro-transitions active; **`.eco-reduced-motion`** and `backdrop-filter: none !important` are reserved strictly for **`Ultra-Eco`**, `.high-contrast`, and `@media (prefers-reduced-motion: reduce)`.
- **Win32 Cutout Region Clipping (`window:set-overlay-cutouts`) & Docked Sidebar (`260..=640` px):** `OverlayCutoutSync` (`App.tsx`) batches `[data-aether-cutout="true"]` rects (plus docked `SidebarAppWebView` insets) to `webview2_hooks/cutouts.rs` (`SetWindowRgn` + `RGN_DIFF` + 512-entry `RegionSignatureCache`), rendering popovers/dropdowns cleanly over live 60 FPS video without hiding child WebViews.
