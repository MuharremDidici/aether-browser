# Aether Browser v2 — Product Requirements Document (PRD)

**Version:** 2.6.8 (Native Rust + System WebView2 + `aether-tunnel` + Hardened Vault Pro)  
**Status:** Implemented & Verified Specification  
**Target Platform:** Windows 10 / 11 (x64)  
**Runtime Stack:** Native Rust (`stable-x86_64-pc-windows-msvc` · `tao` + `wry` + `webview2-com` + `adblock-rust` + `arti-client`) · System WebView2 · React 19 + TypeScript + Pure Vite 6 + Tailwind Chrome UI

---

## 1. Executive Summary & Problem Statement

### 1.1 Vision
**Aether Browser v2 (v2.6.8)** is a next-generation native Windows desktop web browser engineered for **ultra-low CPU, GPU, and RAM consumption**, **real 4-engine network + cosmetic + scriptlet ad blocking**, **built-in DoH/DPI/Tor tunneling (`aether-tunnel`)**, **active GX+ resource limiters**, and **maximum default security**. By combining a **pure-Rust native host (`aether-browser.exe`)** with the OS-native **Microsoft Edge WebView2** rendering engine and Brave's **`adblock-rust`** filter engine, Aether delivers 100% modern web compatibility at a fraction of the footprint of mainstream Chromium or Electron browsers.

### 1.2 Why Modern Browsers Bloat — and Why Aether v2 Eliminated Electron
Mainstream browsers (Chrome, Edge, Firefox) and Electron shells routinely consume **4 GB–12 GB of RAM** and **10%–35% idle CPU/GPU** during a 20–40 tab workflow. Aether v2 completely purged all Electron v1 runtime/build dependencies (`electron`, `electron-vite`, `src/main/`, `src/preload/`) in favor of **Pure Vite (`vite.config.ts` → `out/renderer/`)** embedded into a **Native Rust + System WebView2** executable:

| Dimension | Electron (v1, Purged) | Native Rust + WebView2 (v2.6.8) | Improvement |
| :--- | :--- | :--- | :--- |
| **Host Process Runtime** | Node.js + V8 + Bundled Chromium | Pure compiled Rust (`aether-browser.exe`) | **Zero Node.js / V8 host attack surface** |
| **Frontend Toolchain** | `electron-vite` + `electron` | Pure Vite 6 + React 19 + Vitest | **Zero Electron dependency bloat** |
| **Distributable Binary Size** | ~180–220 MB | **~27–29 MB** (`rust-embed` embeds `out/renderer/`) | **~87% smaller binary** |
| **Idle CPU Utilization** | ~0.8% – 2.0% | **~0.1%** (delayed `ICoreWebView2_3::TrySuspend()`) | **~85–95% lower idle CPU** |
| **Baseline RAM Footprint** | ~180–300 MB | **60%–75% lower RAM** (shared OS WebView2 + `EmptyWorkingSet`) | **60%–75% lower RAM** |
| **Resource Governance** | Chromium timer throttling only | **Delayed `TrySuspend()` + Full Hibernation + Win32 Job CPU Cap + RAM Cap + CDP Network Cap** | **True active resource ceilings** |
| **Ad & Tracker Blocking** | JS domain matcher | **4-Engine `adblock-rust`** + `$redirect` surrogates + 37+ scriptlets + `< 5 ms` binary snapshot cache | **Sub-millisecond Rust engine** |
| **Network Privacy Tunnel** | None (OS proxy only) | **`aether-tunnel`** (Local HTTP/CONNECT proxy, DoH, Fast Access DPI, embedded Arti/Tor) | **Built-in censorship & DNS resistance** |
| **Vault Cryptography** | Node `crypto` JS Buffers | **Pure-Rust `aes-gcm` + AAD + `scrypt` (`N=2^17`) + HMAC-SHA256 + `zeroize` + TOTP + HIBP + DPAPI** | **Memory-safe, guaranteed key wiping** |

---

## 2. Quantitative Performance Targets (v2.6.8)

Measured on a reference Windows 11 machine (Intel Core i5 / AMD Ryzen 5, 16 GB RAM, integrated GPU):

| Metric | v2.6.8 Target | Measurement / Mechanism |
| :--- | :--- | :--- |
| **Idle CPU Usage** (10 open tabs, 1 active static page) | **~0.1% (strictly < 0.5%)** | Aether-PID-scoped `sysinfo` telemetry over 60 s idle. |
| **Idle GPU Usage** (browser focused, static page) | **~0% (strictly < 0.5%)** | Eco/Ultra-Eco `backdrop-filter: none` fallback, no decorative idle pulse animations, and suspended background WebViews. |
| **Suspended Tab CPU / GPU** (`TrySuspend()`) | **0.0% CPU / 0.0% GPU** | Smart delayed `ICoreWebView2_3::TrySuspend()` skipping active/split/pinned/audible tabs. |
| **Hibernated Tab RAM Footprint** | **0 MB renderer RAM** (~2 KB Rust struct) | Child `WebView2` completely destroyed; zero OS renderer PID until restored. |
| **Filter Engine Cold Init** | **< 5 ms** (warm cache) | Pre-serialized `adblock-rust` binary snapshot cache on disk. |
| **Native Executable Size** | **~27–29 MB** | `cargo build --release` single MSVC binary with embedded `out/renderer/` (`rust-embed`). |
| **Cold Startup Time** (launch to interactive Omnibox) | **< 500 ms** | Native Rust binary init + local `aether://localhost` custom protocol mount. |
| **Warm Tab Switch Latency** (live/suspended tab) | **< 25 ms** | `ICoreWebView2_3::Resume()` + native `set_bounds` activation. |
| **Network Shield (`adblock-rust`) Latency** | **< 0.1 ms per request** | 4-engine evaluation inside `add_WebResourceRequested` (`RwLock` read concurrency). |
| **Telemetry Monitor Overhead** | **< 0.05% CPU** | Dedicated background Rust thread refreshing only Aether + child WebView2 PIDs. |

---

## 3. Complete Professional Browser Feature Matrix

### 3.1 Tab Management, Spatial Studio Shells, Containers & Workspaces
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **Spatial Studio, Unified Island & Classic Chrome Shells** | P0 | Three switchable browser shell styles (`chromeStyle`: `'island'` **Unified Island**, `'spatial'` **Spatial Studio** with vertical rail + `AuraCaptionBar` + collapsible `GlassDrawer`, and `'classic'`), plus optional **Framed Rounded Stage** (`framedCanvas`) with Win32 rounded viewport clipping and **Zen Mode** (`Alt+Z`, floating `ZenCommandIsland` hiding chrome chrome until hovered/expanded). |
| **Horizontal & Vertical Tab Layouts** | P0 | Instant toggle (`Alt+Shift+V`) between horizontal tab strip (`UnifiedIslandBar` / `Titlebar`) and collapsible vertical tab sidebar (`VerticalTabBar`) with search, plus Compact Mode density toggle. |
| **Tab Groups & Auto Tab Islands** | P0 | Create, rename, color-code, collapse/expand tab groups, plus automatic domain-based **Tab Islands** (`autoTabIslands`). |
| **Pinned Tabs** | P0 | Compact icon-only pinned tabs protected from accidental close, suspension, and automatic hibernation. |
| **Two-Tier Suspension & Hibernation** | P0 | **Tier 1:** Delayed OS-level `ICoreWebView2_3::TrySuspend()` (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 0 s`), strictly sparing active, split-view, pinned, audible, internal, and `about:blank` tabs. **Tier 2:** Full `WebView2` destruction after `hibernateAfterMinutes` (`0 MB` renderer RAM) or manual Hibernate (`Ctrl+Shift+E`). |
| **Split View** | P0 | Side-by-side dual `WebView2` panes (`Ctrl+\`) with draggable ratio divider (`0.20`–`0.80`), independent focus, swap panes, and deterministic Rust `compute_split_bounds` geometry. |
| **Multi-Account Container Workspaces** | P0 | Four default workspaces (**Personal** `persist:personal`, **Work** `persist:work`, **Research** `persist:research`, **Private** `private:ephemeral`), each backed by its own dedicated WebView2 data directory (`Profiles/<partition>/`) for true cookie/storage isolation, inline rename/icon/color/theme override (`workspace:update`), Container badge in Omnibox/Tabs, "Move to Container" menu, and ephemeral Private temp-folder sweep on startup/exit. |
| **Visual Tab Switcher & Tab Search** | P0 | Keyboard-navigable Visual Tab Switcher (`Ctrl+Shift+Y`) and Tab Search (`Ctrl+Shift+A`) across open & recently closed tabs (`Ctrl+Shift+T`). |

### 3.2 Navigation, Omnibox & Gestures
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **Unified Omnibox** | P0 | Rust-powered (`aether-core::omnibox`) strict URL/domain/localhost/IPv4/IPv6 detection vs. search dispatch with inline Container badge & security indicator. |
| **Intelligent Autocomplete & Privacy Isolation** | P0 | Ranked dropdown combining open tabs, bookmarks, history (excluding private tabs when `exclude_private` is set), and search suggestions. |
| **Built-In + Custom Search Engines & Bangs** | P0 | Built-in engines (DuckDuckGo, Google, Brave, Startpage, Kagi, Wikipedia), user-managed `customSearchEngines` usable in both Omnibox (`@keyword`/`!keyword`) and New Tab Page, plus instant bangs (`!g`, `!ddg`, `!gh`, `!w`, `!yt`, `!mdn`, `!npm`, `!so`, `!r`, `!a`). |
| **Safe Inline Calculator** | P0 | Pure-Rust recursive-descent calculator supporting both raw expressions and leading `=` (`= (128 * 4) / 16` → `32`) with overflow/depth guards and zero `eval()`. |
| **Mouse Gestures** | P1 | Optional right-button drag gestures (`mouseGesturesEnabled`) with non-intrusive HUD for Back, Forward, New Tab, and Close Tab. |

### 3.3 Security, `aether-tunnel`, Password Vault Pro & Native Self-Updater
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **4-Engine Network Shield + Surrogates** | P0 | Isolated `ad_engine`, `tracker_engine`, `malware_engine`, and `annoyance_engine` (`adblock-rust`) hooked into `ICoreWebView2::add_WebResourceRequested`. Blocks third-party iframes (`document` → `subdocument`), serves built-in `$redirect` surrogates (`200 OK` with exact MIME + CORS) or `204 No Content`, and supports per-site granular Shield overrides (`SiteShieldOverride`). |
| **Cosmetic CSS, Cookie Banners & 37+ Scriptlets** | P0 | All-frame `AddScriptToExecuteOnDocumentCreated` injection (including iframes) providing domain cosmetic CSS, cookie banner auto-dismissal, YouTube ad cleaning, and 37+ uBO/Brave scriptlets. |
| **Safe Browsing, IDN Homograph Guard & Popup Blocker** | P0 | Main-frame and `NewWindowRequested` threat checks blocking malware/phishing domains, RFC 3492 punycode/mixed-script/brand homograph attacks, dangerous URI schemes (`javascript:`, `file:`, `vbscript:`, `ms-msdt:`, `search-ms:`, `data:text/html`), and non-user-initiated popups. |
| **Default-On Anti-Fingerprinting, `Sec-GPC: 1`, DoH & WebRTC** | P0 | Deterministic all-frame Canvas (`toDataURL`/`toBlob`/`getImageData`), WebGL, and AudioContext noise; `Sec-GPC: 1` HTTP header + `navigator.globalPrivacyControl = true`; DNS-over-HTTPS (`cloudflare`/`quad9`/`mullvad`/`nextdns`/`adguard`/`custom`); WebRTC non-proxied UDP block; Privacy Sandbox & `msSmartScreenProtection` telemetry disabled; WebView2 Tracking Prevention aligned with `blockThirdPartyCookies`. |
| **Aether Tunnel (`crates/aether-tunnel`)** | P0 | Built-in local authenticated HTTP/CONNECT proxy (`407` constant-time Basic auth) supporting **Off**, **DoH**, **Fast Access DPI** (SNI splitting), **Embedded Arti/Tor** (with circuit rotation & exit country selection), and **Custom Upstream Proxy** (`customProxyUrl`), with HTTPS exit-IP probes and strict SSRF/Teredo/short-octal-hex IPv4/cloud-metadata defense. |
| **HTTPS-Only & Tracking Param Stripping** | P0 | Single-pass `NavigationStarting` tracking parameter stripping (`utm_*`, `fbclid`, `gclid`, `mc_eid`, etc.) and `http://` → `https://` upgrades respecting localhost, allowlist, and per-site overrides. |
| **Per-Site Permissions, Forgetful Domains & Panic Burn** | P0 | Persistent per-origin permissions (`permissions.json`) for camera, microphone, geolocation, notifications, clipboard, media, and external links via WebView2 `PermissionRequested`, **Forgetful Domains** auto-cleanup on tab/session close, selective Clear Browsing Data, and one-click **Panic Burn** (`security:panic-burn`). |
| **Pure-Rust Password Vault Pro + HIBP + DPAPI Secrets** | P0 | `crates/aether-vault`: 10-char min master password, `scrypt` (`log_n = 17` prod / `12` test, `r 1..=8`, `256 MiB` cap), per-entry AES-256-GCM with AAD, whole-vault HMAC-SHA256 integrity MAC, 5-fail exponential lockout, monotonic idle auto-lock, full `zeroize` on lock/drop, **RFC 6238 TOTP 2FA Authenticator**, **CSPRNG Password Generator**, **Password Health Dashboard**, **HIBP k-anonymity Breach Checks** (`vault:check-breaches`), **DPAPI** encrypted `aiApiKey` in `settings.json` (`secrets.rs`), and native Win32 clipboard scrubbing (`clipboard:*`). |
| **Native Self-Updater & Windows Installer** | P0 | `crates/aether-app/src/updater.rs` & `installer.rs`: GitHub Releases version check, `FILE_SHARE_READ` single-handle TOCTOU-safe staging, fail-closed `SHA256SUMS.txt` verification (`strictUpdateSignature`), Authenticode-signed portable + Inno Setup installer (`SignedUninstaller=yes`, split `AetherHTML`/`AetherPDF`/`AetherWEBP` ProgIDs, silent install support), and portable `--install` registration. |

### 3.4 Productivity, AI, Media & Developer Tools
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **Opera-Style Sidebar Apps & Privacy-First AI Assistant** | P0 | Slim collapsible Sidebar Apps rail (WhatsApp, Telegram, Discord, ChatGPT, or custom web apps) plus **AI Assistant** panel supporting **Local Ollama** (100% private) or BYOK (OpenAI / Anthropic / Custom with DPAPI-encrypted `aiApiKey`) with one-click **Summarize Current Page** (`ai:summarize-tab`), multi-turn chat (`ai:chat`), and request cancellation (`ai:cancel`). |
| **Global Media & PiP Hub** | P0 | Lists all audible/media tabs across workspaces (`media:list`) with Play/Pause, Mute/Unmute, Video Pop-out (PiP), Jump-to-Tab, Pause All, and Mute All (`media:control`). |
| **Page Snapshot (Visible, Region & Full-Page CDP Screenshots)** | P0 | Viewport, custom region (`RegionCaptureOverlay`), or full-page CDP (`Page.captureScreenshot`) capture (`screenshot:capture`) with preview, Copy PNG to Clipboard, and Save PNG. |
| **Firefox-Grade Reader View + TTS Read Aloud** | P0 | XSS-safe structured `{ tag, text }` block extraction (zero `dangerouslySetInnerHTML`), Serif/Sans/Mono/Dyslexic fonts, line-height/width/theme controls, and Web Speech API **Read Aloud** (Play/Pause/Stop + 0.75x–2x rate). |
| **1-Click Browser Data Importer** | P0 | Detects installed **Chrome, Edge, Brave, Opera, Opera GX, and Firefox** profiles (`importer:detect`) and imports bookmarks/history/passwords (`importer:run`) without locking running browsers. |
| **Bookmarks, History, Downloads, Boosts & Sessions** | P0 | 250 ms debounced async atomic JSON persistence in `%APPDATA%\AetherBrowser`; Netscape HTML bookmark import/export; workspace-scoped History; streaming SHA-256 + NTFS MOTW (`Zone.Identifier`) + safe `ShellExecuteW` Downloads; persistent per-site **Site Boosts** (Force Dark/CSS); **Quick Notes**, **Reading List**, **Focus Timer**, **QR Share**, **Saved Sessions**, and **Crash Recovery Banner**. |

### 3.5 Performance Monitor, GX+ Limiters & Aura Glass + Eco Chrome UI
| Feature | Priority | Detailed Requirement |
| :--- | :--- | :--- |
| **GX+ Resource Limiter & Live Task Manager** | P0 | Real-time Win32 Job Object **CPU Limiter** (10–100%), progressive **RAM Limiter** (256–16384 MB + Hard Limit + `EmptyWorkingSet` + `SetMemoryUsageTargetLevel`), CDP **Network Limiter** (Down/Up KB/s), one-click **Trim Memory**, and per-process/per-tab CPU/RAM table with Hibernate, Wake, and Kill Tab Process. |
| **Eco Mode Profiles** | P0 | `Performance`, `Balanced`, `Eco` (default), and `Ultra-Eco` profiles controlling `trySuspendDelaySecs`, `hibernateAfterMinutes`, `memoryTrimEnabled`, `memoryUsageTargetLow`, and motion/blur reduction. |
| **Aura Glass + Eco Chrome UI & Instant 5-Language i18n** | P0 | **27 granular split React contexts** (`contexts.ts`, incl. `TabsRefContext`), lazy-mounted popovers/modals, Win32 `SetWindowRgn` cutout region clipping (`window:set-overlay-cutouts`) for live floating overlays over 60 FPS video, Aura Glass translucent `backdrop-filter` chrome surfaces with automatic `backdrop-filter: none` fallback under Eco/Ultra-Eco and `prefers-reduced-motion`, customizable New Tab Page widgets (`ntpWidgets`), multi-theme & scheduled theme system, and 100% key-parity localization across `TR`, `EN`, `DE`, `FR`, and `ES`. |

---

## 4. User Personas

1. **Elena — Senior Systems / Full-Stack Engineer ("40-Tab Power User"):** Runs Rust/Docker/VS Code alongside 40+ docs and localhost tabs. Uses Spatial Studio, Work/Research Containers, Split View, Auto Tab Islands, and RAM/CPU Limiters so builds never swap to disk.
2. **Marcus — Privacy Researcher ("Zero-Track Maximalist"):** Relies on 4-engine `adblock-rust` + 37+ scriptlets, `aether-tunnel` (DoH / Tor), default-on Anti-Fingerprinting, Forgetful Domains, Panic Burn, and the offline pure-Rust Vault Pro (with built-in TOTP, Health & HIBP auditing).
3. **Priya — Mobile/Laptop Executive ("All-Day Battery"):** Uses delayed `ICoreWebView2_3::TrySuspend()`, `Eco`/`Ultra-Eco` modes, Zen Mode, Reader View Read Aloud, and the Eco-fallback Aura Glass UI (`backdrop-filter: none` under Eco) for maximum Windows laptop battery life.
4. **David — Security Architect ("Hardened Desktop Auditor"):** Audits memory-safe Rust host code, zero Electron/Node.js host attack surface, authenticated CSPRNG WebMessage boundaries, TOCTOU-safe SHA-256 + Authenticode self-updates, DPAPI secrets, NTFS MOTW download tagging, and strict CSP on `aether://localhost`.

---

## 5. Non-Functional Requirements

- **Memory Safety & Security:** Host browser logic written in safe Rust (`aether-core`, `aether-shield`, `aether-tunnel`, `aether-vault`, `aether-app`); zero Node.js/V8 in the host process; all web pages isolated in OS AppContainer WebView2 processes.
- **Reliability & Crash Recovery:** 250 ms debounced background atomic write-then-rename (`*.tmp` → `rename`) in `%APPDATA%\AetherBrowser`, with `session.active` crash sentinel and one-click crash session restoration (`session:restore-crash`).
- **Frontend Transport:** `aether-core` serializes all IPC payloads in `camelCase` (`#[serde(rename_all = "camelCase")]`). `aetherClient.ts` communicates over the native Rust WebView2 JSON-RPC bridge (`window.ipc`) with a lazy in-memory preview fallback for `pnpm dev` and Vitest unit tests.
- **Privacy & Network Transparency:** Zero analytics, zero crash uploads, and zero user-tracking beacons. Automatic background network activity is strictly limited to optional community filter list updates (`crates/aether-shield/src/updater.rs`, 15 MiB cap, ETag/304) and optional GitHub Releases update checks (`autoCheckUpdates`); translation, HIBP k-anonymity breach checks, and AI requests occur only when explicitly invoked by the user.

---

## 6. Release Milestones

| Milestone | Scope | Exit Criteria |
| :--- | :--- | :--- |
| **v1.0 (Archived / Purged)** | Legacy Electron + TypeScript prototype; fully removed in v2.0. | Replaced by Pure Vite + Native Rust. |
| **v2.0-Wave 1: Core, Shield, Vault & Pure Vite** | MSVC Cargo workspace (`stable-x86_64-pc-windows-msvc`), `aether-core` (models, hibernation, importer, omnibox, async storage, scoped telemetry), `aether-shield` (4-engine, surrogates, 37+ scriptlets, IDN/Safe Browsing, snapshot cache), `aether-vault` (`scrypt N=2^17`, AAD + HMAC-SHA256, lockout, TOTP, Health), Pure Vite + split React contexts + 5-locale i18n + Vitest suite. | `cargo test` & `cargo clippy -D warnings` green; `pnpm typecheck`, `pnpm test`, `pnpm build:renderer` green. |
| **v2.6.8: Native App, Tunnel, Spatial Studio & Security Audit** | `aether-tunnel` (DoH, DPI bypass, embedded Arti/Tor, custom upstream proxy, SSRF/Teredo defense), `aether-app` (`limiter.rs`, `webview2_hooks/` security/cutouts/CDP/media/Reader, `updater.rs`, `installer.rs`, `browser/` Containers/AI/Importer/Permissions/Panic Burn), DPAPI `aiApiKey`, HIBP breach checks, Spatial Studio / Unified Island / Zen Mode UI, 27 split React contexts, and hardened CI/CD & Inno Setup installer. | Full workspace `cargo fmt --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `pnpm typecheck`, `pnpm build:renderer`, `pnpm test`, and release packaging green. |

---

## 7. Next-Generation Roadmap (`v2.7` → `v2.8` → `v3.0`)

Following the verified **v2.6.8** baseline, Aether Browser's forward engineering roadmap is split into three milestone PRDs under `docs/prd/`:

| Milestone | PRD Document | Core Scope |
| :--- | :--- | :--- |
| **v2.7** | [docs/prd/PRD-01-v2.7-UX-Visual-AI-Streaming.md](prd/PRD-01-v2.7-UX-Visual-AI-Streaming.md) | Real-time AI token streaming, enhanced visual/UX ergonomics, tab & workspace workflow refinements, and zero-regression Eco UI polish. |
| **v2.8** | [docs/prd/PRD-02-v2.8-Security-Vault-Hello-Sync.md](prd/PRD-02-v2.8-Security-Vault-Hello-Sync.md) | Windows Hello biometric/PIN Vault unlock, zero-knowledge E2EE Sync (`aether-core::sync`), and workspace-integrated adversarial fuzzing & property-based security tests. |
| **v3.0** | [docs/prd/PRD-03-v3.0-Native-Rust-Chrome-Shell.md](prd/PRD-03-v3.0-Native-Rust-Chrome-Shell.md) | Hybrid transition to a native Rust Direct2D/DirectComposition chrome shell (`crates/aether-shell-native`) eliminating the permanent Chrome UI WebView2, `HRGN` cutout complexity, and focus/Z-order latency (`< 150 ms` cold window, `~80–120 MB` idle RAM, `120/144 FPS`, `0` cutout glitches) while retaining OS WebView2 for web content. |

> **Scope Deferral Note:** **Windows Code Signing Certificate / Authenticode SmartScreen signing** is explicitly **deferred / out of scope** across `v2.7`, `v2.8`, and `v3.0` per product owner decision and is not part of upcoming implementation waves.

