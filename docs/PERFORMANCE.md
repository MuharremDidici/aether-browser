# Aether Browser v2 — Performance & Resource Optimization Blueprint

**Version:** 2.6.7 (Native Rust + System WebView2 + GX+ Resource Limiters + Aura Glass & Eco Split-Context UI)  
**Targets:** ~0.1% Idle CPU · ~0% Idle GPU · 60–75% Lower RAM than Electron · 0 MB Hibernated Tab RAM · < 5 ms Warm Shield Init · ~27–29 MB Native Binary

---

## 1. Why Native Rust + System WebView2 Beats Electron & Mainstream Browsers

Aether v2 eliminates Electron entirely (`electron`, `electron-vite`, `src/main/`, `src/preload/` purged) and replaces it with a **~27–29 MB compiled Rust executable (`aether-browser.exe`)** driving Windows' shared evergreen **WebView2** runtime:

1. **Zero Node.js / Zero Bundled Chromium:** Shares Windows' OS WebView2 runtime across tabs, cutting baseline RAM by **60%–75%** and eliminating V8/Node main-process overhead.
2. **Smart Delayed `ICoreWebView2_3::TrySuspend()`:** Suspends hidden background tabs at **0.0% CPU / 0.0% GPU** after the Eco profile's configured delay while strictly sparing active, split-view, pinned, audible, internal, and `about:blank` tabs. Resumes in **< 25 ms**.
3. **Active Opera GX+ Resource Limiters:** Real Win32 Job Object CPU caps, progressive RAM limiters (`EmptyWorkingSet` + `SetMemoryUsageTargetLevel(LOW)` + Hard Limit tab hibernation), and real CDP Network throttling (`Network.emulateNetworkConditions`).
4. **< 5 ms Warm Adblock Engine Init:** `aether-shield` persists a pre-compiled `adblock-rust` binary snapshot cache on disk so startup avoids re-parsing tens of thousands of text rules.
5. **Aura Glass + Eco 27-Context Chrome UI:** 27 granular React contexts (`SettingsCoreContext`, `MetricsContext`, `ShieldStatsContext`, `OverlayCoreContext`, `TabsCoreContext`, `TabsRefContext`, etc. — no monolithic `TelemetryContext`), lazy-mounted popovers/modals, Win32 `SetWindowRgn` cutout region clipping (`window:set-overlay-cutouts`) for 60 FPS live-over-video floating overlays, and Aura Glass translucent `backdrop-filter` chrome surfaces with automatic `backdrop-filter: none` fallback under Eco/Ultra-Eco (`.eco-reduced-motion`, `html.aether-eco`), `.high-contrast`, and `prefers-reduced-motion`.

---

## 2. Two-Tier Background Tab Governance

Orchestrated by `crates/aether-core/src/hibernation.rs`, `crates/aether-app/src/browser/`, and `crates/aether-app/src/webview2_hooks/`:

### Tier 1 — Smart Delayed OS Suspension (`ICoreWebView2_3::TrySuspend()`)
- **Selection (`select_tabs_to_suspend`):** Runs periodically and suspends background tabs only once `now - tab.last_active_at >= policy.try_suspend_delay_secs * 1000` **and** `policy.throttle_background_tabs == true`.
- **Strict Protections (Never Suspended):**
  - Active tab or either pane of an active Split View
  - Pinned tabs (`tab.is_pinned`)
  - Audible tabs playing audio/video (`tab.is_audible`)
  - Already suspended or hibernated tabs
  - Internal `aether://` pages and `about:blank`
- **Result:** Windows suspends all renderer threads and GPU compositing for that tab (**0.0% CPU, 0.0% GPU**) while preserving DOM/scroll state for sub-25 ms `Resume()`.

### Tier 2 — Full Tab Hibernation (Complete WebView Destruction)
- **Trigger:** When a background tab remains idle past `policy.hibernate_after_minutes`, when the **RAM Hard Limit** selects heaviest idle tabs (`select_tabs_for_ram_limit`), or on manual **Hibernate / Hibernate All Inactive (`Ctrl+Shift+E`)**.
- **Eligibility (`is_tab_eligible_for_hibernation`):** Enforces the same active/split/pinned/audible/internal/`about:blank` guards.
- **Mechanism:** Destroys the child `ICoreWebView2Controller` completely, terminating its OS renderer process and reclaiming **100%** of its RAM (**0 MB renderer RAM**; only ~2 KB of metadata remains in Rust). Clicking the tab recreates a fresh child WebView2 in its workspace container (`Profiles/<partition>/`).

---

## 3. Eco Mode Profiles (`src/shared/constants.ts` & `crates/aether-core/src/models/`)

Switchable live from the Toolbar Eco Popover, Command Palette (`Ctrl+K`), Settings, or Performance Page:

| Parameter | `Performance` | `Balanced` | `Eco` *(Default)* | `Ultra-Eco` |
| :--- | :---: | :---: | :---: | :---: |
| **`trySuspendDelaySecs` (`TrySuspend`)** | Disabled (`0`, throttling off) | `30 sec` | `10 sec` | `0 sec` (Immediate) |
| **`hibernateAfterMinutes`** | Disabled (`0` min) | `15 min` | `5 min` | `2 min` |
| **`throttleBackgroundTabs`** | `false` | `true` | `true` | `true` |
| **`backgroundFrameRate`** | `60 FPS` | `15 FPS` | `5 FPS` | `1 FPS` |
| **`memoryTrimEnabled` (`EmptyWorkingSet`)** | `false` | `true` | `true` | `true` |
| **`memoryUsageTargetLow` (`SetMemoryUsageTargetLevel`)** | `false` | `false` | `true` | `true` |
| **`aggressiveGc`** | `false` | `false` | `true` | `true` |
| **`blockHeavyMedia`** | `false` | `false` | `false` | `true` |
| **`hardwareAcceleration`** | `true` | `true` | `true` | `false` (`--disable-gpu`) |
| **`suspendAudiolessBackgroundMedia`** | `false` | `true` | `true` | `true` |
| **Chrome UI Motion & Glass** | Aura Glass + Smooth 150 ms | Aura Glass + Smooth 150 ms | `backdrop-filter: none` + Reduced Motion (`html.aether-eco`) | `backdrop-filter: none` + `.eco-reduced-motion` (`0.001ms`) |

---

## 4. Opera GX+ Active Resource Limiters (`crates/aether-app/src/limiter.rs` & CDP)

Configurable live in both `EcoPopover` and `PerformancePage` (`perf:update-limiter`):

| Limiter | OS / Engine Mechanism | Behavior |
| :--- | :--- | :--- |
| **CPU Limiter** (`10%–100%`) | Win32 **Job Object** (`CreateJobObjectW` + `JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP`) | Assigns the browser host process into a Windows Job Object enforcing a hard kernel CPU rate cap (`percent * 100` basis points). |
| **RAM Limiter** (`256–16,384 MB` + Hard Limit) | Win32 **`K32EmptyWorkingSet`** + WebView2 **`SetMemoryUsageTargetLevel(LOW)`** + `select_tabs_for_ram_limit()` | Trims working sets across tracked Aether + WebView2 PIDs when memory approaches the cap; when **Hard Limit** is enabled, automatically hibernates the heaviest idle background tabs until total RAM drops under budget. |
| **Network Limiter** (Download / Upload KB/s) | WebView2 CDP **`Network.emulateNetworkConditions`** (`apply_network_throttle_cdp`) | Throttles download and upload throughput (`0` = unlimited) directly inside WebView2's Chromium network stack without OS proxy hacks. |
| **One-Click Trim Memory** (`perf:trim-memory`) | `limiter::trim_process_memory` | Immediately calls `EmptyWorkingSet` across Aether & child processes and reports freed MB back to the UI. |
| **End Tab Process** (`perf:kill-tab`) | Controller close / hibernate | Immediately releases a misbehaving tab's renderer process from the Task Manager table. |

---

## 5. Network-Level Shield & Binary Snapshot Cache Savings

Every commercial news/social site loads 20–60 third-party ad, analytics, session-replay, and retargeting scripts:
- **Pre-Download Blocking (`add_WebResourceRequested`):** Evaluating the 4-engine `adblock-rust` shield under a `RwLock` takes **< 0.1 ms** per request and cancels ad/tracker/cryptominer/3P-iframe requests *before* network bytes or V8 compilation occur — saving **30%–55%** of page-load CPU and **25%–45%** of per-tab renderer RAM.
- **`< 5 ms` Binary Snapshot Cache:** `aether-shield` serializes compiled filter engines to disk (`save_snapshot_to_disk` / `load_snapshot_from_disk`), eliminating slow rule re-parsing on subsequent launches.

---

## 6. Storage I/O & Telemetry Architecture

### 6.1 Debounced Background Async Storage (`crates/aether-core/src/storage/`)
- All JSON mutations (`settings.json`, `history.json`, `bookmarks.json`, `session.json`, `permissions.json`, `boosts.json`, etc.) enqueue onto a dedicated **`aether-storage-writer`** background thread that coalesces rapid writes over a **250 ms** debounce window and commits atomically (`*.tmp` → `rename`).
- `record_history()` uses O(1) move-to-front ordering, and `import_bookmarks_html()` batches all imported bookmarks into a single disk write — eliminating UI thread stalls during navigation or large imports.
- Explicit `flush()` on clean exit guarantees zero data loss and removes the `session.active` crash sentinel.

### 6.2 Aether-Scoped Background Telemetry (`crates/aether-core/src/telemetry.rs` & `main.rs`)
- Telemetry runs on a **dedicated background Rust thread** (never blocking the `tao` UI event loop) and pushes snapshots via `window.__aetherEmit(event:metrics-updated)` (paused/throttled when Performance telemetry consumers are inactive via `perf:set-telemetry-active`).
- **Zero Global Process Bleed:** Uses WebView2's `ICoreWebView2Environment8::GetProcessInfos` (`get_webview_process_pids`) + parent-PID-tree fallback to refresh **only** Aether's host PID and its own child WebView2 processes — eliminating both full-OS `sysinfo` scans on startup and false counts from unrelated Microsoft Edge / Teams WebView2 instances.
- **Honest GPU & Per-Tab Metrics:** Reports real per-process and per-tab CPU/RAM (zero fabricated `mem_kb / 4` or `cpu * 0.2` GPU heuristics; real WebView2 GPU process PID metrics are reported when available).

---

## 7. Aura Glass + Eco 27-Context Chrome UI (`src/renderer/`)

Electron and unoptimized glassmorphic web shells frequently burn 5%–15% integrated GPU on unconditional `backdrop-filter: blur(...)`, continuous idle CSS animations, and full-tree React re-renders. Aether v2.6.7 pairs an **Aura Glass** visual craft with strict **Eco + GPU discipline**:
- **Aura Glass with Automatic Eco / Reduced-Motion Fallback:** Active overlays, popovers, capsules, and rails use translucent `backdrop-filter` chrome surfaces (`.aether-glass`, `.aether-glass-popover`, `.aether-glass-capsule`, `.aether-rail-card`, `.surface-popover`), while static New Tab cards (`.aether-ntp-surface`) avoid offscreen blur render targets. Under `Eco` / `Ultra-Eco` (`html.aether-eco`, `.eco-reduced-motion`), `.high-contrast`, `html.aether-reduced-motion`, or `@media (prefers-reduced-motion: reduce)`, all glass surfaces automatically degrade to `backdrop-filter: none !important` with solid/elevated surface tokens.
- **Zero Decorative Idle Animations:** Continuous decorative pulse animations are disallowed; status indicators (such as active Tunnel connecting dots in `AuraCaptionBar.tsx`) and `animate-spin` spinners are strictly conditional on non-idle work and suppressed when `Eco` / `Ultra-Eco` reduced-motion is active.
- **Zero Idle Timers:** Focus Timer, TOTP countdown (`TotpCodeDisplay`), Vault lockout countdown, and New Tab Clock intervals run **only** when their respective feature is active/visible and clean up immediately on unmount/lock.
- **27 Granular Split React Contexts + Conditional Lazy Mounting:** High-frequency updates (`MetricsContext`, `ShieldStatsContext`, `StatusBarContext`, `FocusTimerContext`, `ToastListContext`, `OmniboxOverlayContext`, `CutoutVersionContext`) are isolated from `SettingsCoreContext`, `TabsCoreContext`, `TabsRefContext`, `OverlayCoreContext`, `TunnelContext`, and `AppUpdateContext` (with no monolithic `TelemetryContext`), and all floating popovers/modals in `App.tsx` mount lazily only when open.
- **Win32 Cutout Region Clipping (`window:set-overlay-cutouts`):** `OverlayCutoutSync` (`App.tsx`) tracks floating UI bounds (`[data-aether-cutout="true"]`) and sends batched region rects to `crates/aether-app/src/webview2_hooks/cutouts.rs` (`SetWindowRgn` with `RGN_DIFF` + signature deduplication), rendering floating popovers/dropdowns/toasts cleanly over live 60 FPS video without hiding child WebViews. Only full-viewport overlays (`ReaderOverlay`, `RegionCaptureOverlay`) toggle `window:set-overlay-visible(true)`.
- **Pure Vite Code-Splitting (`vite.config.ts`):** Splits `react-vendor`, `icons`, `i18n`, and app chunks cleanly into `out/renderer/` for fast initial Chrome UI paint.
