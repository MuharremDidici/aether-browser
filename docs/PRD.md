# Aether Browser v2 — Product Requirements Document (PRD)

**Version:** 2.0 (Native Rust + System WebView2 Architecture)  
**Status:** Canonical Specification  
**Target Platform:** Windows 10 / 11 (x64)  
**Runtime Stack:** Native Rust (`tao` + `wry` + `webview2-com` + `adblock-rust`) · System WebView2 · React + TypeScript + Vite + Tailwind Chrome UI

---

## 1. Executive Summary & Problem Statement

### 1.1 Vision
**Aether Browser v2** is a next-generation native Windows desktop web browser engineered for **ultra-low CPU, GPU, and RAM consumption**, **real network + cosmetic ad blocking**, and **maximum default security**. By combining a **pure-Rust native host (`aether-browser.exe`)** with the OS-native **Microsoft Edge WebView2** rendering engine and Brave's **`adblock-rust`** filter engine, Aether delivers 100% modern web compatibility at a fraction of the footprint of Chromium/Electron browsers.

### 1.2 Why Modern Browsers Bloat — and Why We Migrated from Electron to Native Rust
Modern mainstream browsers (Chrome, Edge, Firefox) and Electron-based shells routinely consume **4 GB–12 GB of RAM** and **10%–35% idle CPU/GPU** during a normal 20–40 tab workflow. Aether v1 proved the UX and architecture on Electron, and **Aether v2** eliminates Electron's remaining runtime overhead by migrating the entire browser host to **Native Rust + System WebView2**:

| Dimension | Electron (v1) | Native Rust + WebView2 (v2) | Improvement |
| :--- | :--- | :--- | :--- |
| **Host Process Runtime** | Node.js + V8 + Bundled Chromium | Pure compiled Rust (`aether-browser.exe`) | **Zero Node.js / V8 overhead** |
| **Distributable Binary Size** | ~180–220 MB | **~10–15 MB** (embeds `out/renderer/` via `rust-embed`) | **~92% smaller binary** |
| **Idle CPU Utilization** | ~0.8% – 2.0% | **~0.1%** (with `ICoreWebView2_3::TrySuspend()`) | **~85–95% lower idle CPU** |
| **Baseline RAM Footprint** | ~180–300 MB | **60%–75% lower RAM** (shares OS WebView2 runtime) | **60–75% lower RAM** |
| **Background Tab Power** | Chromium throttling only | **OS-level `TrySuspend()` (0% CPU/GPU) + Full Destruction (0 MB)** | **True zero-CPU background tabs** |
| **Ad & Tracker Blocking** | JS-based domain list | **Brave `adblock-rust` (EasyList/EasyPrivacy/uBlock + Cosmetic CSS + YouTube Ad Cleaner)** | **Sub-millisecond Rust engine** |
| **Vault Cryptography** | Node `crypto` JS Buffers | **Pure-Rust `aes-gcm` + `scrypt` + `zeroize`** | **Memory-safe, guaranteed key zeroing** |

---

## 2. Quantitative Performance Targets (v2)

Measured on a reference Windows 11 machine (Intel Core i5 / AMD Ryzen 5, 16 GB RAM, integrated GPU):

| Metric | v2 Target | Measurement Methodology |
| :--- | :--- | :--- |
| **Idle CPU Usage** (10 open tabs, 1 active static page) | **~0.1% (strictly < 0.5%)** | OS-level process telemetry via `sysinfo` across all Aether & WebView2 processes over 60 s idle. |
| **Idle GPU Usage** (browser focused, static page) | **~0% (strictly < 0.5%)** | Zero `backdrop-blur` / idle CSS animations in Chrome UI; suspended background WebViews. |
| **Suspended Tab CPU / GPU** (`TrySuspend()`) | **0.0% CPU / 0.0% GPU** | Windows OS suspends the hidden WebView2 renderer process via `ICoreWebView2_3::TrySuspend()`. |
| **Hibernated Tab RAM Footprint** | **0 MB renderer RAM** (~2 KB Rust struct) | Child `WebView2` completely destroyed; zero OS renderer PID until restored. |
| **Native Executable Size** | **~10–15 MB** | `cargo build --release` single native binary with embedded React Chrome UI (`rust-embed`). |
| **Cold Startup Time** (launch to interactive Omnibox) | **< 500 ms** | Native Rust binary init + local `aether://` custom protocol mount. |
| **Warm Tab Switch Latency** (live/suspended tab) | **< 25 ms** | `ICoreWebView2_3::Resume()` + native `set_bounds` activation. |
| **Network Shield (`adblock-rust`) Latency** | **< 0.1 ms per request** | Rust compiled EasyList/EasyPrivacy/uBlock evaluation inside `add_WebResourceRequested`. |
| **Telemetry Monitor Overhead** | **< 0.05% CPU** | Native `sysinfo` crate polling in Rust background task. |

---

## 3. Complete Professional Browser Feature Matrix

### 3.1 Tab Management & Workspaces
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **Horizontal & Vertical Tab Layouts** | P0 | Instant toggle (`Ctrl+Shift+V`) between classic horizontal tab strip and collapsible vertical tab sidebar with search. |
| **Tab Groups** | P0 | Create, rename, color-code, collapse/expand, and organize tabs into groups. |
| **Pinned Tabs** | P0 | Compact icon-only pinned tabs protected from accidental close and automatic hibernation. |
| **Two-Tier Suspension & Hibernation** | P0 | **Tier 1:** Automatic OS-level `ICoreWebView2_3::TrySuspend()` on background tabs (`0% CPU/GPU`, instant resume). **Tier 2:** Full `WebView2` destruction after idle threshold (`0 MB` renderer RAM), preserving URL/title/favicon/group/workspace; one-click manual hibernate & "Hibernate All Inactive". Never hibernates active, split-view, pinned, or audible tabs. |
| **Split View** | P0 | Side-by-side dual `WebView2` panes (`Ctrl+\`) with draggable ratio divider (`0.20`–`0.80`), independent focus, swap panes, and deterministic Rust `compute_split_bounds` geometry. |
| **Workspaces / Profiles** | P0 | Isolated workspaces (*Default*, *Work*, *Research*, *Private*) with custom icons/colors and dedicated WebView2 data directories / ephemeral Private mode. |
| **Tab Utilities** | P0 | New tab, close, reopen closed stack (`Ctrl+Shift+T`), duplicate, mute/unmute, zoom (`Ctrl++`/`Ctrl+-`/`Ctrl+0`). |

### 3.2 Navigation & Omnibox
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **Unified Omnibox** | P0 | Rust-powered (`aether-core::omnibox`) URL/domain/localhost detection vs. search query dispatch with inline security grade badge. |
| **Intelligent Autocomplete** | P0 | Ranked dropdown combining open tabs, bookmarks, history, and search suggestions. |
| **Search Bangs** | P0 | Instant prefix routing: `!g` (Google), `!ddg` (DuckDuckGo), `!gh` (GitHub), `!w` (Wikipedia), `!yt` (YouTube), `!mdn` (MDN), `!npm` (npm). |
| **Safe Inline Calculator** | P0 | Pure-Rust safe arithmetic parser (`= (128 * 4) / 16` → `32`) with zero `eval()` and one-click clipboard copy. |

### 3.3 Security & Privacy Shield (`aether-shield` & `aether-vault`)
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **Network-Level Ad, Tracker & Cryptominer Shield** | P0 | Powered by Brave's **`adblock-rust`** hooked into `ICoreWebView2::add_WebResourceRequested`. Returns an empty `204` response *before* download/JS parse for EasyList, EasyPrivacy, uBlock, cryptominer, and custom rules. Live per-tab and global block counters + per-site allowlist. |
| **Cosmetic CSS Element Hiding & YouTube Ad Cleaner** | P0 | Injected via `AddScriptToExecuteOnDocumentCreated` to hide ad containers, sponsored slots, cookie banners, and auto-skip/clean YouTube ad overlays. |
| **Anti-Fingerprinting** | P0 | Deterministic Canvas 2D noise, WebGL vendor/renderer spoofing, AudioContext jitter, `navigator.hardwareConcurrency` / `deviceMemory` clamping, and `navigator.globalPrivacyControl = true`. |
| **HTTPS-Only & Tracking Param Stripping** | P0 | Automatic `http://` → `https://` upgrades (excluding localhost/exemptions) and stripping of `utm_*`, `fbclid`, `gclid`, `mc_eid` parameters. |
| **Pure-Rust Encrypted Password Vault** | P0 | `crates/aether-vault` using `aes-gcm` (AES-256-GCM), `scrypt` KDF with random salt, and `zeroize` automatic memory wiping; master password unlock, auto-lock, CRUD, unbiased CSPRNG password generator, and auto-clearing clipboard. |

### 3.4 Productivity, Data & Developer Tools
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **Bookmarks & History** | P0 | Atomic JSON persistence in `%APPDATA%/AetherBrowser`; Bookmarks Bar (`Ctrl+Shift+B`), Netscape HTML import/export, date-grouped searchable History with range clearing. |
| **Downloads with SHA-256 Verification** | P0 | Progress/speed tracking, pause/resume/cancel, open/reveal in Explorer, native Rust `sha2` SHA-256 checksum computation, and dangerous extension flagging (`.exe`, `.msi`, `.bat`, `.ps1`, `.scr`, etc.). |
| **Command Palette (`Ctrl+K`) & Find in Page (`Ctrl+F`)** | P0 | Fuzzy-searchable modal for tabs/actions/Eco modes; floating Find bar with live match counts. |
| **Reader Mode, Screenshot, Print/PDF & DevTools** | P0 | Distraction-free Reader overlay (font/theme controls), viewport capture, Print/PDF, and WebView2 DevTools (`F12`). |

### 3.5 Performance Monitor, Zero-GPU Chrome UI & Customization
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **Live Performance & Resource Monitor** | P0 | Native `sysinfo`-powered dashboard displaying real OS CPU%, RAM (MB), per-process breakdown, RAM/CPU saved by suspension/hibernation/ad-blocking, and one-click hibernate/kill. |
| **Eco Mode Profiles** | P0 | `Performance`, `Balanced`, `Eco`, and `Ultra-Eco` profiles dynamically tuning suspension delay, hibernation threshold, media blocking, and visual effects. |
| **Zero-GPU Chrome UI & Themes** | P0 | React + Tailwind UI served over `aether://` with zero `backdrop-blur-*`, zero idle animations, and Dark / Light / Midnight OLED / System themes. |

---

## 4. User Personas

1. **Elena — Senior Systems / Full-Stack Engineer ("40-Tab Power User"):** Runs Rust/Docker/VS Code alongside 40+ docs and localhost tabs. Needs `< 1%` idle CPU, instant Split View, Workspaces, and Hibernation so builds never swap to disk.
2. **Marcus — Privacy Researcher ("Zero-Track Maximalist"):** Demands real EasyList/EasyPrivacy/YouTube ad blocking without installing third-party extensions, strict anti-fingerprinting, SHA-256 download verification, and an offline pure-Rust AES-256-GCM vault.
3. **Priya — Mobile/Laptop Executive ("All-Day Battery"):** Relies on `ICoreWebView2_3::TrySuspend()` + `Eco`/`Ultra-Eco` modes and zero-GPU matte UI to maximize battery life on Windows laptops.
4. **David — Security Architect ("Hardened Desktop Auditor"):** Values memory-safe Rust host code, zero Node.js runtime attack surface, OS AppContainer WebView2 isolation, and zero external telemetry.

---

## 5. Non-Functional Requirements

- **Memory Safety & Security:** Host browser logic written in safe Rust (`aether-core`, `aether-shield`, `aether-vault`, `aether-app`); zero Node.js/V8 in the host process; all web pages isolated in OS-sandboxed WebView2 processes.
- **Reliability:** Atomic write-then-rename persistence (`*.tmp` → `rename`) in `%APPDATA%/AetherBrowser`; crash-safe session restore.
- **Frontend Compatibility:** `aether-core` serializes all IPC payloads in `camelCase` (`#[serde(rename_all = "camelCase")]`), allowing the exact same React Chrome UI (`src/renderer/`) to run seamlessly on Native Rust WebView2 (`window.ipc`), Electron fallback (`window.aether`), or standalone preview.
- **Zero Telemetry:** Zero analytics, crash uploads, or background phone-home requests.

---

## 6. Release Milestones

| Milestone | Scope | Exit Criteria |
| :--- | :--- | :--- |
| **v1.0 (Complete)** | Electron + TypeScript + React prototype, 43/43 Vitest tests, full UI & architecture validation. | Verified end-to-end baseline. |
| **v2.0-M1: Rust Workspace & Core** | Rust toolchain (`stable-x86_64-pc-windows-gnu`), Cargo workspace, `crates/aether-core` (models, hibernation, layout, omnibox, storage, `sysinfo` telemetry). | `cargo test -p aether-core` green. |
| **v2.0-M2: Rust Shield & Vault** | `crates/aether-shield` (`adblock-rust` + cosmetic CSS + YouTube cleaner + anti-FP) & `crates/aether-vault` (`aes-gcm` + `scrypt` + `zeroize`). | `cargo test -p aether-shield -p aether-vault` green. |
| **v2.0-M3: Native App & Zero-GPU UI** | `crates/aether-app` (`tao` + `wry` + `webview2-com` + `TrySuspend()` + `add_WebResourceRequested` + `rust-embed`) + `aetherClient.ts` native IPC bridge + zero-GPU CSS audit. | `pnpm build:renderer` & `cargo build --release` succeed; `aether-browser.exe` launches cleanly. |
| **v2.0-GA: Full Verification** | Full `cargo test --workspace`, `pnpm test`, `pnpm typecheck`, release binary smoke verification & security audit. | Zero errors, all Rust & Vitest tests passing. |
