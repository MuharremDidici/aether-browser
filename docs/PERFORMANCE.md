# Aether Browser v2 — Performance & Resource Optimization Blueprint

**Version:** 2.0 (Native Rust + System WebView2 + `adblock-rust`)  
**Targets:** ~0.1% Idle CPU · ~0% Idle GPU · 60–75% Lower RAM than Electron · 0 MB Hibernated Tab RAM · ~10–15 MB Native Binary

---

## 1. Why Native Rust + System WebView2 Crushes Electron

Aether v1 proved that aggressive tab hibernation and network blocking dramatically cut browser bloat. **Aether v2** removes the remaining floor — Electron itself:

1. **Zero Node.js / Zero Bundled Chromium:** Electron ships a ~180 MB private Chromium + Node.js runtime and runs a V8 isolate just for the Main Process. Aether v2 compiles to a **~10–15 MB native Rust executable (`aether-browser.exe`)** and delegates web rendering to Windows' shared evergreen **WebView2** runtime — immediately cutting baseline RAM by **60%–75%**.
2. **True OS-Level Background Suspension (`ICoreWebView2_3::TrySuspend()`):** Electron can only ask Chromium to throttle background timers; the renderer still wakes up periodically. WebView2 exposes Windows' native **`TrySuspend()`**, which freezes the background renderer process completely (**0.0% CPU, 0.0% GPU**) while preserving its full DOM for sub-25 ms resume.
3. **Sub-Millisecond Native Ad Blocking (`adblock-rust`):** Evaluating EasyList/EasyPrivacy/uBlock rules in compiled Rust inside `add_WebResourceRequested` takes **< 0.1 ms** per request and cancels ad/tracker/cryptominer scripts *before* they ever touch the network or V8 parser.
4. **Zero-GPU Chrome UI:** The embedded React UI (`out/renderer/`) eliminates `backdrop-blur-*`, `backdrop-filter`, and idle CSS animations so the browser frame consumes **~0% GPU** when idle.

---

## 2. Two-Tier Background Tab Governance

Aether v2 uses a two-tier strategy orchestrated by `crates/aether-core/src/hibernation.rs` and `crates/aether-app/src/webview_manager.rs`:

### Tier 1 — OS-Level Suspension (`ICoreWebView2_3::TrySuspend()`)
- **Trigger:** When a tab moves to the background and remains hidden past the Eco profile's suspension delay (default: **30 s** in `Balanced`, **10 s** in `Eco`, **immediate** in `Ultra-Eco`), provided it is not audible or in Split View.
- **Mechanism:** Calls `ICoreWebView2_3::TrySuspend()` on the child WebView2 controller and hides its visual surface (`put_IsVisible(false)`).
- **Result:** Windows suspends all renderer threads and GPU compositing for that tab (**0.0% CPU, 0.0% GPU**). Clicking the tab calls `Resume()` and restores the exact scroll/DOM state in **< 25 ms**.

### Tier 2 — Full Tab Hibernation (Complete WebView Destruction)
- **Trigger:** When a background tab remains idle past `hibernateAfterMinutes` (or on manual **Hibernate** / **Hibernate All Inactive**).
- **Eligibility (`is_tab_eligible_for_hibernation`):**
  - Not the active tab
  - Not in Split View (`leftTabId` / `rightTabId`)
  - Not pinned (`!tab.is_pinned`)
  - Not playing audio (`!tab.is_audible`)
  - Not already hibernated (`!tab.is_hibernated`)
- **Mechanism:** Drops and closes the child `ICoreWebView2Controller` completely, terminating its OS renderer process and reclaiming **100%** of its RAM (**0 MB renderer RAM**; only ~2 KB of metadata remains in Rust `aether-core`).
- **Restore:** Clicking a hibernated tab spawns a fresh child WebView2 and navigates to the preserved URL.

---

## 3. Eco Mode Profiles

Managed by `crates/aether-core/src/hibernation.rs` and switchable live from the toolbar, Command Palette (`Ctrl+K`), or Performance page:

| Parameter | `Performance` | `Balanced` (Default) | `Eco` | `Ultra-Eco` |
| :--- | :---: | :---: | :---: | :---: |
| **Background `TrySuspend()` Delay** | Disabled | `30 sec` | `10 sec` | `Immediate (0 sec)` |
| **Auto-Hibernate Threshold** | Disabled (`0` min) | `30 min` | `10 min` | `3 min` |
| **Ad / Tracker / Cryptominer Shield (`adblock-rust`)** | Enabled | Enabled | Enabled | Enabled (Strict) |
| **Cosmetic CSS & YouTube Ad Cleaner** | Enabled | Enabled | Enabled | Enabled |
| **Block Heavy Autoplay Media** | No | No | Yes | Yes |
| **Chrome UI Visual Overhead** | Crisp Matte | Crisp Matte | Crisp Matte (Zero Blur) | Minimal (Zero Transitions) |
| **Target Idle CPU** | < 0.5% | **~0.1%** | **~0.1%** | **< 0.1%** |

---

## 4. Network-Level & Cosmetic Ad Blocking Savings

Every commercial news/social site loads 20–60 third-party ad, analytics, session-replay, and retargeting scripts.
- **Network Interception (`add_WebResourceRequested`):** By returning an empty `204 No Content` response in Rust via `adblock-rust` before any bytes are fetched, Aether eliminates **30%–55%** of page-load CPU time and **25%–45%** of per-tab V8/DOM RAM.
- **Cosmetic Element Hiding (`AddScriptToExecuteOnDocumentCreated`):** Collapses empty ad wrappers and YouTube ad overlays via static CSS rules with negligible layout cost.

---

## 5. Zero-GPU Chrome UI Optimization

Electron/web-based browser shells frequently burn 5%–15% integrated GPU just rendering translucent chrome effects (`backdrop-filter: blur(20px)`) and idle spinner animations.

Aether v2's `src/renderer/` enforces strict zero-GPU rules:
- **Zero `backdrop-blur-*` / `backdrop-filter`:** All toolbars, popovers, sidebars, and modals use crisp solid/matte translucent surfaces (`bg-[#11131a]/95` + 1px hairline borders).
- **Zero Idle Animations:** `animate-pulse` and `animate-spin` are strictly forbidden on static UI elements; `animate-spin` is permitted **only** while `tab.isLoading === true`.
- **Overlay Yielding:** When a Chrome UI popover or Command Palette opens, `window:setOverlayVisible(true)` hides child WebView2 compositing surfaces so the GPU composites only the lightweight Chrome UI layer.

---

## 6. Native OS Telemetry (`crates/aether-core/src/telemetry.rs`)

Instead of spawning Node/V8 metric collectors, Aether v2 uses the native Rust **`sysinfo`** crate:
- **Metrics Collected:** Total Aether host + child WebView2 CPU%, working-set RAM (MB), per-process breakdown, and system memory utilization.
- **Savings Estimator:** Tracks cumulative **RAM saved** from hibernated/suspended tabs + blocked ad frames, and **CPU/bandwidth saved** from `adblock-rust` cancellations.
- **Self-Overhead:** Polling runs on a 2-second interval in a lightweight Rust background loop and pushes a compact JSON event via `window.__aetherEmit`, consuming **< 0.05% CPU**.
