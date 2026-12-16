# Aether Browser v2 — Product Requirements Document (PRD)

**Version:** 2.9.2 (Waves 1–3 + Chrome UI Fix Merged · Verified Specification)  
**Status:** Implemented & Verified Specification  
**Target Platform:** Windows 10 / 11 (x64, `stable-x86_64-pc-windows-msvc`)  
**Runtime Stack:** Native Rust (`tao` + `wry` + `webview2-com` + `adblock-rust` + `arti-client` + `ed25519-dalek`) · System WebView2 · React 19 + TypeScript + Pure Vite 6 + Tailwind Chrome UI

---

## 1. Executive Summary & Problem Statement

### 1.1 Vision
**Aether Browser v2 (v2.9.2)** is a native Windows desktop web browser engineered for **low resource overhead**, **4-engine network + cosmetic + built-in scriptlet ad blocking**, **built-in DoH / DPI / Tor IP tunneling (`aether-tunnel`)**, **active GX+ resource limiters + EcoQoS**, **pure-Rust Vault v2 with TPM-CNG Windows Hello**, **zero-knowledge BYOS E2EE Sync**, and **default-on defense-in-depth**. By combining a **19.71 MB pure-Rust host (`aether-browser.exe`)** with Windows' shared **Microsoft Edge WebView2** runtime and Brave's **`adblock-rust`**, Aether eliminates Electron/Node.js entirely while preserving full modern web compatibility.

### 1.2 Why Aether v2 Eliminated Electron — Verified v2.9.2 Reality
Aether v2 purged all legacy Electron v1 code (`electron`, `electron-vite`, `src/main/`, `src/preload/`) in favor of a **Pure Vite 6 (`vite.config.ts` → `out/renderer/`: 66 files, 1.75 MB)** Chrome UI embedded via `rust-embed` into a **Native Rust + System WebView2** binary:

| Dimension | Electron (v1, Purged) | Native Rust + WebView2 (v2.9.2 Verified) |
| :--- | :--- | :--- |
| **Host Process Runtime** | Node.js + V8 + Bundled Chromium | Pure compiled Rust (`aether-browser.exe`, 6-crate Cargo workspace) |
| **Frontend Toolchain** | `electron-vite` + `electron` | Pure Vite 6 + React 19 + Tailwind + Vitest (`66` files, `1.75 MB`) |
| **Release Binary Size** | ~180–220 MB | **19.71 MB** (`opt-level = "z"` workspace + `opt-level = 3` hot crates, LTO fat, symbol strip) |
| **Boot Latency (`aether://newtab`)** | Multi-second startup | **~1.0–1.16 s** cold visible HWND boot (**137.9 ms** warm OS cache) |
| **Idle Memory (`aether://newtab`, 6 s settle)** | ~180–300 MB host + private Chromium | **7 processes** (`1` host + `6` `msedgewebview2.exe`), **54.89 MB Host WS** / **433.74 MB Total WS** |
| **Background Tab Governance** | Chromium timer throttling only | **Event-driven `Condvar` ticker** + **`TrySuspend()`** (`30 s` / `10 s` / `5 s`) + **Windows EcoQoS** + **CDP `HeapProfiler.collectGarbage`** + **Tier 2 Hibernation (0 MB renderer RAM)** + **Job CPU / RAM / Network Caps** |
| **Ad & Tracker Blocking** | JS domain matcher | **4-Engine `adblock-rust`** + `$redirect` surrogates + built-in-only `TRUSTED_SCRIPTLET_PERMISSION` + fast snapshot metadata verification + off-thread recompilation |
| **Network Privacy Tunnel** | None (OS proxy only) | **`aether-tunnel`** (64 KiB relay, `DohConnPool`, DPI SNI split, Arti/Tor IP Tunnel with `X-Aether-First-Party`, `X-Aether-No-Lan: 1`) |
| **Vault, Hello & Sync** | Node `crypto` JS Buffers | **Vault v2 (`scrypt log_n=17`, AES-256-GCM + AAD, HMAC-SHA256, `zeroize`) + Windows Hello v2 (TPM-CNG / DPAPI) + NTFS user-only DACLs + BYOS E2EE Sync** |

---

## 2. Measured Footprint (`v2.9.2`) vs. Long-Term `v3.0` Targets

Measured via `scripts/ui-e2e-gate.ps1` (`8/8` Windows UI E2E checks passing) on `aether://newtab` with a clean temporary profile after a 6 s settle window:

| Metric | Verified `v2.9.2` Measurement | `PRD-03` (`v3.0` Phases 3.1–3.4) Target | Mechanism / Honest Explanation |
| :--- | :---: | :---: | :--- |
| **Release Binary (`aether-browser.exe`)** | **19.71 MB** | ~17–18 MB | `opt-level = "z"` + hot-crate `opt-level = 3`, `lto = "fat"`, `panic = "abort"`, `strip = "symbols"`, `codegen-units = 1` |
| **Renderer Bundle (`out/renderer/`)** | **66 files · 1.75 MB** | Retired in Phases 3.1–3.4 | Pure Vite 6 split chunks embedded via `rust-embed` |
| **Cold Visible HWND Boot** | **~1.0–1.16 s** (**137.9 ms** warm) | **< 500 ms** (`< 150 ms` frame) | Today waits for two WebView2 environments (`persist:chrome` + `persist:personal`); Direct2D/DComp chrome in PRD-03 removes Chrome WebView2 |
| **Idle Process Count (`aether://newtab`)** | **7 processes** (`1` host + `6` WebView2) | Fewer processes | Dual WebView2 environments (`persist:chrome` + `persist:personal`) |
| **Idle Working Set (`aether://newtab`)** | **54.89 MB Host WS · 433.74 MB Total WS** | **< 250 MB** idle RAM | Down from `64.32 MB` Host / `438.10 MB` Total; hitting `< 250 MB` awaits PRD-03 Phases 3.1–3.4 Direct2D/DComp chrome replacement |
| **Automated Test & Verification Gate** | **873 / 873** unit/integration tests + **4** fuzzers + **8/8** UI E2E | Maintained | `530` Rust tests (`aether-app` 273, `aether-core` 97, `aether-tunnel` 65, `aether-shield` 59, `aether-vault` 30, `aether-shell-native` 6) + `343` Vitest tests (`42` files) |
| **Hibernated Tab Renderer RAM** | **0 MB** | **0 MB** | Child `ICoreWebView2Controller` destroyed; zero OS renderer PID |
| **Telemetry & Savings Accuracy** | Honest process attribution | Honest process attribution | GPU % reports Chromium `--type=gpu-process` CPU usage (not DXGI shader/VRAM); savings display as **`Est. RAM Saved`** |

---

## 3. Complete Browser Feature Matrix (`v2.9.2`)

### 3.1 Tab Management, Chrome Shells, Containers & Workspaces
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **Spatial Studio, Unified Island & Classic Chrome Shells** | Shipped | Three switchable shells (`chromeStyle`: `'island'` Unified Island, `'spatial'` Spatial Studio with `AuraCaptionBar` + collapsible `GlassDrawer`, `'classic'`), **Framed Rounded Stage** (`framedCanvas`), and **Zen Mode** (`Alt+Z`). |
| **Horizontal & Vertical Tab Layouts** | Shipped | Instant toggle (`Alt+Shift+V`) between horizontal strip (`UnifiedIslandBar` / `Titlebar`) and collapsible vertical sidebar (`VerticalTabBar`) with search + Compact Mode. |
| **Tab Groups & Auto Tab Islands** | Shipped | Create, rename, color-code, collapse/expand tab groups + automatic domain-based **Tab Islands** (`autoTabIslands`). |
| **Pinned Tabs** | Shipped | Compact icon-only pinned tabs protected from close, suspension, and automatic hibernation. |
| **Two-Tier Suspension, EcoQoS & Hibernation** | Shipped | **Tier 1:** Delayed `ICoreWebView2_3::TrySuspend()` (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 5 s`, sparing active/split/pinned/audible/loading/internal/`about:blank` tabs) + Windows **EcoQoS** (`SetProcessInformation` ExecutionSpeed + `BELOW_NORMAL_PRIORITY_CLASS`) + CDP `HeapProfiler.collectGarbage`. **Tier 2:** Full WebView2 destruction (**0 MB** renderer RAM) or manual Hibernate (`Ctrl+Shift+E`). |
| **Split View** | Shipped | Dual `WebView2` panes (`Ctrl+\`) with draggable ratio (`0.20`–`0.80`), swap panes, and deterministic `compute_split_bounds` geometry. |
| **Multi-Account Container Workspaces** | Shipped | **Personal** (`persist:personal`), **Work** (`persist:work`), **Research** (`persist:research`), **Private** (`private:ephemeral`) + custom containers, backed by dedicated `Profiles/<partition>/` WebContexts and ephemeral Private orphan sweep. |
| **Visual Tab Switcher & Tab Search** | Shipped | Visual Tab Switcher (`Ctrl+Shift+Y`) and Tab Search (`Ctrl+Shift+A`) across open & recently closed tabs (`Ctrl+Shift+T`). |

### 3.2 Navigation, Omnibox, Onboarding & Localization
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **Unified Omnibox & Safe Calculator** | Shipped | Rust `aether-core::omnibox` strict URL/domain/localhost/IPv4/IPv6 detection vs. search, custom engines, instant bangs (`!g`, `!ddg`, `!gh`, `!w`, `!yt`, etc.), and pure-Rust recursive-descent calculator (zero `eval()`). |
| **3-Step Onboarding Wizard & OS Locale Detection** | Shipped | `OnboardingModal.tsx` guides first-run language, theme/shell, and browser import; initial locale detected automatically via Windows **`GetUserDefaultUILanguage`** (`settings.rs`). |
| **100% 5-Locale UI Parity** | Shipped | Full key-parity localization across **`EN`**, **`TR`**, **`DE`**, **`FR`**, and **`ES`** (`tests/i18n-parity.test.ts`). |
| **5,000-Match Cross-Frame Find-in-Page** | Shipped | Non-destructive CSS Custom Highlight API search (`cdp.rs`) supporting up to **5,000 matches** across open `shadowRoot` and accessible same-origin `iframe` documents. |
| **Mouse Gestures** | Shipped | Optional right-button drag gestures (`mouseGesturesEnabled`) for Back, Forward, New Tab, and Close Tab. |

### 3.3 Security, `aether-tunnel`, Vault v2 + Windows Hello & BYOS E2EE Sync
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **4-Engine Network Shield + Built-In-Only Scriptlets** | Shipped | Isolated `ad`, `tracker`, `malware`, and `annoyance` engines (`adblock-rust`) with third-party iframe blocking, `$redirect` surrogates, fast snapshot metadata verification, and off-thread recompilation. Remote/custom lists are stripped of **`TRUSTED_SCRIPTLET_PERMISSION`** (built-in lists only). |
| **Zero-Global Anti-FP, SmartScreen Default-On & Tracking Prevention** | Shipped | All-frame Anti-FP (`WeakSet`/`WeakMap`/non-registered `Symbol()`, **zero `window.__aether*` JS globals**), safe `WEBGL_debug_renderer_info` normalization, `Sec-GPC: 1`, real `STRICT`/`BALANCED`/`NONE` WebView2 Tracking Prevention, **SmartScreen default-on (opt-out)** on web tabs (`persist:chrome` offline UI stripped), opt-in `StrictOriginIsolation` (`false` default), and native `CalculateNativeWinOcclusion` restored. |
| **Aether Tunnel (`crates/aether-tunnel`)** | Shipped | Authenticated local HTTP/CONNECT proxy (64 KiB relay buffers, `subtle::ConstantTimeEq` 407 + rate limiting, `BasicAuthenticationRequested` gated on `uri_matches_local_proxy` + `auth_realm`), persistent TLS **`DohConnPool`** (4 idle/endpoint, 45 s TTL), Fast Access DPI, Tor **IP Tunnel** with `X-Aether-First-Party` isolation, and **`X-Aether-No-Lan: 1`** skipping OS clearnet DNS whenever any proxy is active. |
| **Vault v2, TPM-CNG Windows Hello & NTFS DACLs** | Shipped | `scrypt` (`log_n = 17`), per-entry AES-256-GCM + AAD, whole-vault HMAC-SHA256, `zeroize`, DPAPI-pepper-bound `vault.lockout.json` MAC, protected **NTFS user-only DACLs**, TOTP, Password Health & HIBP k-anonymity checks, plus **Windows Hello v2 TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER`) with DPAPI fallback, CredUI `EqualSid`, and **1-click Hello unlock inside `PasswordPopover`**. |
| **Deterministic Multi-Device BYOS E2EE Sync** | Shipped | `aether-core::sync`: `SyncEnvelope` v1 (`scrypt` + HKDF-SHA256 + AES-256-GCM + HMAC-SHA256) with LWW + Tombstone CRDT sync for **Bookmarks**, **Settings**, **Workspaces**, **Reading List**, **History**, **Open Tabs**, and **encrypted `vault.enc.json` ciphertext envelope** across `.aethersync` bundles and SSRF-guarded BYOS HTTPS servers. |
| **Ed25519 Self-Updater, Downloads & Runtime Security Audit** | Shipped | Download URL allowlist (`https://`, `http://`, `blob:`, `data:`), SHA-256 + NTFS MOTW + `ShellExecuteW`; TOCTOU-safe `FILE_SHARE_READ` updater with **`ed25519-dalek::verify_strict`** (`require-release-signing` / `AETHER_REQUIRE_RELEASE_SIGNING=1`); `security:get-audit` live runtime booleans (`ed25519KeyConfigured`, `authenticodeSigned`, `helloHardwareBacked`, `smartscreenEnabled`, `strictTrackingPrevention`, `strictOriginIsolation`). |

### 3.4 Productivity, Streaming AI, Media & Importer
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **Streaming Privacy-First AI Assistant** | Shipped | `ai:chat-stream` + `ai:cancel` real-time token streaming for Local Ollama (100% private) and BYOK (OpenAI / Anthropic / Custom with DPAPI-encrypted `aiApiKey`), `<think>` filtering, and Private-mode context blocks. |
| **In-Place Translation + Privacy Notice** | Shipped | Translates pages/snippets in-place (`translator.rs`) with Private/forgetful-domain guards and an explicit external-translation privacy notice in the UI. |
| **Multi-Profile Browser Data Importer** | Shipped | Detects `Default` + `Profile 1..N` across Chrome, Edge, Brave, Opera, Opera GX, Vivaldi, and Firefox (`importer.rs`); imports bookmarks/history directly and passwords via CSV. |
| **Media Hub, Page Snapshot, Reader View + TTS** | Shipped | Global Media & PiP Hub, Visible/Region/Full-Page CDP screenshots, XSS-safe Reader View + Web Speech TTS, O(1) indexed History, Site Boosts, Quick Notes, Reading List, Focus Timer, and Crash Recovery. |
| **GX+ Limiters & Event-Driven Eco Chrome UI** | Shipped | Win32 Job Object CPU cap, PID-filtered RAM limiter, CDP Network limiter, `Condvar` ticker (120 ms / 2 s / 20 s / 60 s), `aether-chrome://localhost/favicon/<hash>` 256-entry LRU cache, `TabMetricsContext` (`event:tab-metrics-updated`), 29 split React contexts, and `Eco` preserving animations (`Ultra-Eco` / `prefers-reduced-motion` only for motion-kill). |

---

## 4. Explicit Scope Boundaries & Known Limitations

1. **Windows 10 / 11 x64 Only:** Built exclusively on `stable-x86_64-pc-windows-msvc` using Win32, COM WebView2, DPAPI, and TPM-CNG.
2. **Commercial Authenticode Signing Pending:** `.github/workflows/release.yml` contains optional `WINDOWS_SIGN_PFX` signing scaffolding, while commercial EV/OV Authenticode certificate provisioning remains pending (`authenticodeSigned: false` on unsigned builds).
3. **BYOS-Only E2EE Sync:** Supports local `.aethersync` file bundles and Bring-Your-Own-Server (BYOS) HTTPS endpoints only; Aether operates no hosted cloud sync service.
4. **No Chrome / WebExtensions (MV3) Runtime:** Third-party browser extensions are not supported.
5. **Tor Mode Is an IP Tunnel:** Embedded Arti/Tor provides IP tunneling with first-party isolation (`X-Aether-First-Party`) without `.onion` hidden services (`tor-hsclient`) or pluggable transports/bridges.
6. **`aether-shell-native` Phase 3.0 Only:** Native Direct2D/DirectComposition chrome replacement (PRD-03 Phases 3.1–3.4) has not yet replaced the `persist:chrome` React WebView2.

---

## 5. Release Milestones & Forward Roadmap

| Milestone | Scope | Current Status |
| :--- | :--- | :--- |
| **v1.0 (Archived / Purged)** | Legacy Electron + TypeScript prototype; completely removed in v2.0. | Purged |
| **v2.0 – v2.6.8 (Historical Baseline)** | Native Rust + WebView2 host (`aether-core`, `aether-shield`, `aether-vault`, `aether-tunnel`, `aether-app`), Pure Vite React Chrome UI, GX+ Limiters, Spatial Studio shells. | Superseded by `v2.9.2` |
| **v2.7 – v2.9.2 (Waves 1–3 + Chrome UI Fix)** | Streaming AI (`PRD-01`), UI E2E Gate (`8/8`), TPM-CNG Windows Hello + BYOS E2EE Sync + 4 `cargo-fuzz` targets (`PRD-02`), `aether-shell-native` Phase 3.0 foundation, EcoQoS + `Condvar` governance, `aether-chrome://localhost/favicon/<hash>` + `TabMetricsContext`, Ed25519 `verify_strict` updater, built-in-only scriptlets, zero `window.__aether*` globals, SmartScreen default-on, NTFS user-only DACLs, and 3-step Onboarding. | **Shipped & Verified (`873/873` tests + `8/8` UI E2E)** |
| **v3.0 (PRD-03 Phases 3.1–3.4)** | Incremental Direct2D + DirectComposition native Rust chrome shell (`crates/aether-shell-native`) retiring the `persist:chrome` React WebView2 and GDI `HRGN` cutouts (`< 500 ms` cold boot, `< 250 MB` idle RAM) while retaining OS WebView2 for web content. | **Phase 3.0 Foundation Landed; Phases 3.1–3.4 Next** ([PRD-03](prd/PRD-03-v3.0-Native-Rust-Chrome-Shell.md)) |
