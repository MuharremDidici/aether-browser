# Aether Browser — Product Requirements Document (PRD)

**Version:** 2.9.2 + Phase 3.x Dual-Mode Native D2D Shell (Waves 5–8 Merged · Verified Specification)  
**Status:** Implemented & Verified Dual-Mode Specification  
**Target Platform:** Windows 10 / 11 (x64, `stable-x86_64-pc-windows-msvc`)  
**Runtime Stack:** Native Rust (`tao` + `wry` + `webview2-com` + `aether-shell-native` Direct2D/DirectWrite/D3D11/DirectComposition + `adblock-rust` + `arti-client` + `ed25519-dalek`) · System WebView2 (`SharedTabEnvManager`) · React 19 + TypeScript + Pure Vite 6 + Tailwind (`html.aether-mica`) Chrome UI

---

## 1. Executive Summary & Problem Statement

### 1.1 Vision
**Aether Browser (`v2.9.2` + Phase 3.x Dual-Mode Native D2D Shell)** is a native Windows desktop web browser engineered for **low resource overhead**, **4-engine network + cosmetic + built-in scriptlet ad blocking**, **built-in DoH / DPI / Arti Tor (`.onion` v3 + bridges + Ephemeral Private Tor)**, **active GX+ resource limiters + EcoQoS**, **pure-Rust Vault v2 (Passwords, Cards & Addresses + closed Shadow-DOM autofill + TPM-CNG Windows Hello)**, **zip-slip-safe MV3/Chrome extensions**, **zero-knowledge BYOS E2EE Sync**, and **default-on defense-in-depth**. By shipping a **21.03 MB (`22,049,792` bytes) pure-Rust binary (`aether-browser.exe`)** supporting both **Mode A (`aura-webview`)** and **Mode B (`--native-shell` / `native-d2d`)**, Aether eliminates Electron/Node.js entirely while preserving full modern web compatibility.

### 1.2 Why Aether Eliminated Electron — Verified Wave 8 Dual-Mode Reality
Aether purged all legacy Electron v1 code (`electron`, `electron-vite`, `src/main/`, `src/preload/`) in favor of a single **21.03 MB** native Rust binary (`SHA-256: 5B06545A79E2891E2AE423A15D6C1FAFBB700A2E0CB2DAB71E208FD742A147CA`):

| Dimension | Electron (v1, Purged) | Mode A — `aura-webview` (Verified) | Mode B — `--native-shell` / `native-d2d` (Verified) |
| :--- | :--- | :--- | :--- |
| **Host Process Runtime** | Node.js + V8 + Bundled Chromium | Pure compiled Rust (`aether-browser.exe`) + React 19 Chrome WebView2 (`persist:chrome`) | Pure compiled Rust (`aether-browser.exe`) + Direct2D + DirectWrite + D3D11 + DirectComposition (`aether-shell-native`) |
| **Frontend Toolchain** | `electron-vite` + `electron` | Pure Vite 6 + React 19 + Tailwind + Vitest (`out/renderer/` embedded via `rust-embed`) | Zero Chrome/NTP WebView2 processes on launch |
| **Release Binary Size** | ~180–220 MB | **21.03 MB (`22,049,792` bytes)** | Same single `target/release/aether-browser.exe` binary |
| **Cold Boot Latency (Win 11)** | Multi-second startup | **1081.7 ms** visible HWND (`8784986`, `<= 2500 ms` budget) | **457.6 ms** visible HWND (`5245546`, `1334x848`, **2.36x faster**) |
| **Memory & Process Footprint** | ~180–300 MB host + private Chromium | **7 processes** (`<= 10`), **56.3 MB** Host WS (`<= 75 MB`), **446.9 MB** Total WS (`<= 475 MB`), **396.6 MB** Private | **1 process** (`aether-browser.exe` only), **82.0 MB** Host / Total WS (**81.7% lower RAM**), **85.83 MB** Private (**78.4% lower**) |
| **Background Tab & Env Governance** | Chromium timer throttling only | `SharedTabEnvManager` (single Direct HTTP/3 QUIC env + lazy Tunneled env, `SetProfileName` per workspace) + `Condvar` ticker + `TrySuspend()` (`30 s` / `10 s` / `5 s`) + EcoQoS + Tier 2 Hibernation (**0 MB** renderer RAM) + Job CPU / RAM / Network Caps | Native D2D chrome + OS WebView2 for web content + clean `WM_CLOSE` teardown (`exitCode=0`) |
| **Ad & Tracker Blocking** | JS domain matcher | **4-Engine `adblock-rust`** + single-pass `evaluate_network_request_fast` + `$redirect` surrogates + built-in-only scriptlets + fast snapshot verification + off-thread recompilation | Shared `aether-shield` Rust engine |
| **Network Privacy Tunnel** | None (OS proxy only) | **`aether-tunnel`** (lazy 0-thread `start_lazy_off_with_preferred_port`, 64 KiB relay, `DohConnPool`, DPI SNI split, Arti/Tor `.onion` v3 + `tor_bridges` + `tor_ephemeral_private`, `X-Aether-No-Lan: 1`) | Shared `aether-tunnel` Rust engine |
| **Vault, Hello, Extensions & Sync** | Node `crypto` JS Buffers | **Vault v2 (Passwords + Cards/Addresses `card:`/`address:` AAD + closed Shadow-DOM autofill) + TPM-CNG Hello + NTFS DACLs + BYOS E2EE Sync + zip-slip-safe MV3/Chrome extension extractor (`64 MB`/`2,048` files)** | Shared `aether-vault` and `aether-core` Rust engines |

---

## 2. Measured Dual-Mode Benchmarks (Windows 11)

Measured via `scripts/ui-e2e-gate.ps1` (**8/8** checks PASS, `out/ui-e2e-report.json`) for Mode A (`aura-webview`) and live `--native-shell` verification for Mode B (`native-d2d`):

| Metric | Mode A — `aura-webview` (Verified) | Mode B — `--native-shell` / `native-d2d` (Verified) | Mechanism / Explanation |
| :--- | :---: | :---: | :--- |
| **Release Binary (`aether-browser.exe`)** | **21.03 MB (`22,049,792` bytes)** | **21.03 MB (`22,049,792` bytes)** | `SHA-256: 5B06545A79E2891E2AE423A15D6C1FAFBB700A2E0CB2DAB71E208FD742A147CA` (`opt-level = "z"` + hot-crate `3`, `lto = "fat"`, symbol strip) |
| **Cold Visible HWND Boot** | **1081.7 ms** (HWND `8784986`, `<= 2500 ms` budget) | **457.6 ms** (HWND `5245546`, `1334x848`, **2.36x faster**) | Mode A initializes React Chrome WebView2 + `SharedTabEnvManager`; Mode B renders natively via Direct2D + DirectWrite + D3D11 + DirectComposition |
| **Process Count** | **7 processes** (`<= 10`) | **1 process** (`aether-browser.exe` only) | Mode B runs with zero Chrome/NTP WebView2 processes on launch |
| **Working Set & Private Bytes** | **56.3 MB** Host WS (`<= 75 MB`) · **446.9 MB** Total WS (`<= 475 MB`) · **396.6 MB** Total Private | **82.0 MB** Host / Total WS (**81.7% lower RAM**) · **85.83 MB** Total Private (**78.4% lower**) | Mode B eliminates Chrome/NTP WebView2 process RAM while keeping `WM_CLOSE` clean teardown (`exitCode=0`) |
| **Interactive Mode A UI E2E Gate** | **8/8 PASS** (`out/ui-e2e-report.json`) | Clean `WM_CLOSE` teardown (`exitCode=0`) | Maximize/restore, resize (`1528x960`), sidebar (`360.8 px`), clean teardown (`exitCode=0`), zero host profile pollution |
| **Automated Test & Audit Gate** | **935 / 935** automated tests + **4** fuzzers + **0** high/critical prod vulnerabilities + **100%** 5-locale parity | Shared verification across workspace | **578** Rust tests (`aether-app` 304, `aether-core` 103, `aether-tunnel` 67, `aether-shield` 61, `aether-vault` 32, `aether-shell-native` 11) + **357** Vitest tests (`44` files) |
| **Hibernated Tab Renderer RAM** | **0 MB** | **0 MB** | Child `ICoreWebView2Controller` destroyed; zero OS renderer PID |
| **Telemetry & GPU Accuracy** | Real Windows **DXGI VRAM + PDH GPU %** + Aether-scoped `sysinfo` | Same telemetry engine | `IDXGIAdapter3::QueryVideoMemoryInfo` VRAM + PDH GPU engine `%` + adapter name alongside Chromium GPU-process CPU %; savings labeled **`Est. RAM Saved`** |

---

## 3. Complete Browser Feature Matrix (Wave 8 Verified)

### 3.1 Tab Management, Dual-Mode Shells, Containers & Profiles
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **Dual-Mode Chrome Engine (`aura-webview` / `native-d2d`)** | Shipped | Mode A (`aura-webview`, React 19 + Hardware Windows 11 DWM Mica `html.aether-mica` with zero `backdrop-filter: blur` and 0 `transition-all` / `transition-[width]`) and Mode B (`--native-shell` / `shellEngine: "native-d2d"`, Direct2D + DirectWrite + D3D11 + DirectComposition). |
| **Spatial Studio, Unified Island & Classic Chrome Shells** | Shipped | Three switchable shells (`chromeStyle`: `'island'` Unified Island, `'spatial'` Spatial Studio with `AuraCaptionBar` + collapsible `GlassDrawer`, `'classic'`), **Framed Rounded Stage** (`framedCanvas`), and **Zen Mode** (`Alt+Z`). |
| **Horizontal & Vertical Tab Layouts + Docked Sidebar App** | Shipped | Instant toggle (`Alt+Shift+V`) between horizontal strip and collapsible vertical sidebar, plus a **real docked right `SidebarAppWebView` (`260..=640` px)** in `Sidebar.tsx`. |
| **Tab Groups, Auto Tab Islands & Pinned Tabs** | Shipped | Create, rename, color-code, collapse/expand tab groups, domain-based **Tab Islands** (`autoTabIslands`), and compact pinned tabs protected from close, suspension, and auto-hibernation. |
| **Two-Tier Suspension, EcoQoS & Hibernation** | Shipped | **Tier 1:** Delayed `ICoreWebView2_3::TrySuspend()` (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 5 s`, sparing active/split/pinned/audible/loading/internal/`about:blank` tabs) + Windows **EcoQoS** + CDP `HeapProfiler.collectGarbage`. **Tier 2:** Full WebView2 destruction (**0 MB** renderer RAM) or manual Hibernate (`Ctrl+Shift+E`). |
| **`SharedTabEnvManager` Pooled Containers & Multi-Profile Switcher** | Shipped | `ICoreWebView2Environment10::CreateCoreWebView2ControllerOptions` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`) over a single shared Direct HTTP/3 QUIC env (`--enable-quic`) + lazy Tunneled env (with live migration & lazy spare pre-warming), plus multi-profile manifests & `--profile=<id>` switcher (`aether://profiles`). |
| **Split View, Visual Tab Switcher & Live `CapturePreview` Thumbnails** | Shipped | Dual `WebView2` panes (`Ctrl+\`, ratio `0.20`–`0.80`, deterministic `compute_split_bounds`), Visual Tab Switcher (`Ctrl+Shift+Y`) & Tab Hover Card rendering live PNG `CapturePreview` thumbnails (`aether-chrome://localhost/thumb/<tab_id>`, **24-entry / 6 MB LRU**), and Tab Search (`Ctrl+Shift+A`). |

### 3.2 Navigation, Omnibox, Onboarding & Localization
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **Unified Omnibox & Safe Calculator** | Shipped | Rust `aether-core::omnibox` strict URL/domain/localhost/IPv4/IPv6 detection vs. search, custom engines, instant bangs (`!g`, `!ddg`, `!gh`, `!w`, `!yt`, etc.), and pure-Rust recursive-descent calculator (zero `eval()`). |
| **3-Step Onboarding Wizard & OS Locale Detection** | Shipped | `OnboardingModal.tsx` guides first-run language, theme/shell, and browser import; initial locale detected automatically via Windows **`GetUserDefaultUILanguage`** (`settings.rs`). |
| **100% 5-Locale UI Parity** | Shipped | Full key-parity localization across **`en`**, **`tr`**, **`de`**, **`fr`**, and **`es`** (`tests/i18n-parity.test.ts`). |
| **5,000-Match Cross-Frame Find-in-Page & Real `F12` DevTools Toggle** | Shipped | Non-destructive CSS Custom Highlight API search (`cdp.rs`) supporting up to **5,000 matches** across open `shadowRoot` and same-origin `iframe` documents, plus real `F12` DevTools open/close toggle. |
| **Mouse Gestures** | Shipped | Optional right-button drag gestures (`mouseGesturesEnabled`) for Back, Forward, New Tab, and Close Tab. |

### 3.3 Security, `aether-tunnel`, Vault v2, Extensions & BYOS E2EE Sync
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **4-Engine Network Shield + Fast Path + Built-In-Only Scriptlets** | Shipped | Isolated `ad`, `tracker`, `malware`, and `annoyance` engines (`adblock-rust`) evaluated via single-pass **`ShieldEngine::evaluate_network_request_fast`**, third-party iframe blocking, `$redirect` surrogates, fast snapshot verification, and off-thread recompilation. Remote/custom lists stripped of **`TRUSTED_SCRIPTLET_PERMISSION`**. |
| **Zero-Global Anti-FP, SmartScreen Default-On & Tracking Prevention** | Shipped | All-frame Anti-FP (`WeakSet`/`WeakMap`/non-registered `Symbol()`, **zero `window.__aether*` JS globals**), safe `WEBGL_debug_renderer_info` normalization, `Sec-GPC: 1`, real `STRICT`/`BALANCED`/`NONE` WebView2 Tracking Prevention, **SmartScreen default-on (opt-out)** on web tabs (`persist:chrome` offline UI stripped), opt-in `StrictOriginIsolation` (`false` default), and native `CalculateNativeWinOcclusion` restored. |
| **Aether Tunnel (`crates/aether-tunnel`) with `.onion` v3 & Bridges** | Shipped | Lazy 0-thread `TunnelManager::start_lazy_off_with_preferred_port`, authenticated local HTTP/CONNECT proxy (64 KiB relay, `subtle::ConstantTimeEq` 407 + rate limiting, `BasicAuthenticationRequested` gated on `uri_matches_local_proxy` + `auth_realm`), persistent TLS **`DohConnPool`**, Fast Access DPI, Arti/Tor (`onion-service-client` + `bridge-client`) with **`.onion` v3** (`is_onion_supported() == true`, gated to `TunnelMode::Tor`), **`tor_bridges`**, **`tor_ephemeral_private`**, `X-Aether-First-Party`, and **`X-Aether-No-Lan: 1`**. |
| **Vault v2 (Passwords, Cards & Addresses), Closed Shadow-DOM Autofill & TPM-CNG Hello** | Shipped | `scrypt` (`log_n = 17`), per-entry AES-256-GCM + AAD (including **`VaultCard` & `VaultAddress`** with **`card:` / `address:` AAD domain separation**), **closed Shadow-DOM inline autofill pill** (zero `window.__aether*` globals), whole-vault HMAC-SHA256, `zeroize`, DPAPI-pepper `vault.lockout.json` MAC, NTFS user-only DACLs, TOTP, Health & HIBP checks, plus **Windows Hello v2 TPM-CNG** with DPAPI fallback, CredUI `EqualSid`, and 1-click unlock. |
| **Zip-Slip-Safe MV3/Chrome Extension Extractor & COM Lifecycle** | Shipped | Pure-Rust zip-slip-safe extractor (**64 MB / 2,048 file caps**, `CRX2`/`CRX3`/`ZIP`) + WebView2 COM extension lifecycle + `aether://extensions` management page (`extensionsEnabled`). |
| **Deterministic Multi-Device BYOS E2EE Sync** | Shipped | `aether-core::sync`: `SyncEnvelope` v1 (`scrypt` + HKDF-SHA256 + AES-256-GCM + HMAC-SHA256) with LWW + Tombstone CRDT sync across `.aethersync` bundles and SSRF-guarded BYOS HTTPS servers (no hosted cloud sync server). |
| **Ed25519 Self-Updater, Downloads & Runtime Security Audit** | Shipped | Download URL allowlist (`https://`, `http://`, `blob:`, `data:`), SHA-256 + NTFS MOTW + `ShellExecuteW`; TOCTOU-safe `FILE_SHARE_READ` updater with **`ed25519-dalek::verify_strict`**; `security:get-audit` live runtime booleans. |

### 3.4 Productivity, Streaming AI, DXGI/PDH Telemetry & Importer
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **Streaming Privacy-First AI Assistant & In-Place Translation** | Shipped | `ai:chat-stream` + `ai:cancel` real-time token streaming for Local Ollama and BYOK (DPAPI-encrypted `aiApiKey`), Private-mode context blocks, and in-place translation (`translator.rs`) with explicit privacy notice. |
| **Multi-Profile Browser Data Importer** | Shipped | Detects `Default` + `Profile 1..N` across Chrome, Edge, Brave, Opera, Opera GX, Vivaldi, and Firefox (`importer.rs`); imports bookmarks/history directly and passwords via CSV. |
| **Real Windows DXGI VRAM + PDH GPU Telemetry & GX+ Limiters** | Shipped | Win32 Job Object CPU cap, PID-filtered RAM limiter, CDP Network limiter, `Condvar` ticker (120 ms / 2 s / 20 s / 60 s), real **DXGI (`IDXGIAdapter3::QueryVideoMemoryInfo`) VRAM + PDH GPU engine `%` + adapter name**, `/favicon/<hash>` 256-entry & `/thumb/<tab_id>` 24-entry/6 MB LRU caches, and `TabMetricsContext` decoupling. |

---

## 4. Explicit Scope Boundaries & Known Limitations

1. **Windows 10 / 11 x64 Only:** Built exclusively on `stable-x86_64-pc-windows-msvc` using Win32, Direct2D/DirectComposition, COM WebView2, DPAPI, DXGI/PDH, and TPM-CNG.
2. **Commercial Authenticode Certificate External:** Commercial Windows Authenticode code-signing certificate (`WINDOWS_SIGN_PFX`) is an external release-signing credential (Ed25519 manifest signing + PE check hook exist; `authenticodeSigned: false` on unsigned builds).
3. **No Hosted Centralized Cloud Sync Server:** Sync intentionally uses user-controlled BYOS HTTPS endpoints and local `.aethersync` E2EE bundles; no hosted cloud sync server exists.
4. **MV3 / Chrome Extensions Scope:** Pure-Rust zip-slip-safe extractor (`64 MB` / `2,048` file caps, `CRX2`/`CRX3`/`ZIP`) + WebView2 COM extension lifecycle operate within WebView2's supported extension capabilities rather than full Chrome Web Store API parity.
5. **Tor Mode Scope:** Embedded Arti/Tor (`arti-client` `onion-service-client` + `bridge-client`) supports IP tunneling (`X-Aether-First-Party`), **`.onion` v3 hidden services** (`is_onion_supported() == true`, strictly gated to `TunnelMode::Tor`), **`tor_bridges`**, and **`tor_ephemeral_private`**.
6. **Dual-Mode Shell Scope:** Mode A (`aura-webview`) remains the default full-React chrome shell (`8/8` UI E2E Gate PASS), while Mode B (`--native-shell` / `shellEngine: "native-d2d"`) runs the Phase 3.x Direct2D + DirectWrite + D3D11 + DirectComposition native shell (`457.6 ms` boot, `1` process, `82.0 MB` WS).

---

## 5. Release Milestones & Forward Roadmap

| Milestone | Scope | Current Status |
| :--- | :--- | :--- |
| **v1.0 (Archived / Purged)** | Legacy Electron + TypeScript prototype; completely removed in v2.0. | Purged |
| **v2.0 – v2.6.8 (Historical Baseline)** | Native Rust + WebView2 host (`aether-core`, `aether-shield`, `aether-vault`, `aether-tunnel`, `aether-app`), Pure Vite React Chrome UI, GX+ Limiters, Spatial Studio shells. | Superseded by `v2.9.2` + Wave 8 |
| **v2.7 – v2.9.2 + Phase 3.x Dual-Mode (Waves 1–8)** | Dual-mode `aura-webview` + `--native-shell` (`native-d2d`), `SharedTabEnvManager`, single-pass `evaluate_network_request_fast`, lazy 0-thread `TunnelManager` + Tor `.onion` v3 / bridges / Ephemeral Private Tor, Vault Cards & Addresses + closed Shadow-DOM autofill, zip-slip-safe MV3/Chrome extension extractor + COM lifecycle, Multi-Profile manifests, docked `SidebarAppWebView` (`260..=640` px), Hardware DWM Mica (`html.aether-mica`), `CapturePreview` thumbnail LRU, real DXGI VRAM + PDH GPU telemetry, Ed25519 `verify_strict`, TPM-CNG Hello, BYOS E2EE Sync, and 4 `cargo-fuzz` targets. | **Shipped & Verified (`935/935` automated tests · `8/8` Mode A UI E2E · Mode B `457.6 ms` / `1` process / `82.0 MB` WS)** |
| **PRD-03 Full React Bundle Retirement** | Incremental native Rust replacement of remaining heavy internal `aether://` pages (`SettingsPage`, `VaultPage`, `ExtensionsPage`, etc.) so `out/renderer/` can eventually be retired from `aether-browser.exe`. | **Dual-Mode Live; Incremental Page Migration Ongoing** ([PRD-03](prd/PRD-03-v3.0-Native-Rust-Chrome-Shell.md)) |
