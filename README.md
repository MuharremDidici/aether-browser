# Aether Browser (v2.6.8)

**A next-generation, ultra-low CPU/GPU, maximum-security native desktop web browser** built with **Rust (`tao` + `wry` + `webview2-com`)**, **System WebView2**, Brave's **`adblock-rust`**, **`aether-tunnel` (DoH / DPI bypass / embedded Arti Tor)**, and an **Aura Glass + Eco** **React 19 + TypeScript + Pure Vite + Tailwind** Chrome UI.

> **~0.1% idle CPU · ~0% idle GPU · 60–75% lower RAM than Electron · ~27–29 MB native binary · Zero Electron dependencies · 4-engine `adblock-rust` + 37+ uBO scriptlets · `aether-tunnel` (DoH / Fast Access DPI / Tor) · GX+ CPU/RAM/Network Limiters · Pure-Rust Vault Pro (TOTP + Health + Breaches) · Multi-Account Containers · Privacy-First AI Assistant.**

---

## Why Aether v2 Replaced Electron with Native Rust + WebView2

| Metric | Electron (v1, Purged) | Native Rust + WebView2 (v2.6.8) |
| :--- | :--- | :--- |
| **Host Runtime** | Node.js + V8 + Bundled Chromium | Pure compiled Rust (`aether-browser.exe`) |
| **Frontend Bundler** | `electron-vite` + `electron` (~300 MB dev bloat) | **Pure Vite** (`vite.config.ts` → `out/renderer/`, zero Electron deps) |
| **Binary Size** | ~180–220 MB | **~27–29 MB** (UI embedded via `rust-embed`) |
| **Idle CPU** | ~0.8%–2.0% | **~0.1%** (smart delayed `ICoreWebView2_3::TrySuspend()`) |
| **RAM Footprint** | ~180–300 MB baseline | **60%–75% lower RAM** (shared OS WebView2 + `EmptyWorkingSet`) |
| **Ad & Tracker Blocking** | JS domain matcher | **4-Engine `adblock-rust`** + `$redirect` surrogates + 37+ uBO scriptlets + `< 5 ms` binary snapshot cache |
| **Password Vault** | Node `crypto` | **Pure-Rust `aes-gcm` + `scrypt` (`N=2^17`) + HMAC-SHA256 + `zeroize` + RFC 6238 TOTP** |

---

## Key Features

### Ultra-Low CPU / GPU / RAM Engine & GX+ Resource Limiters
- **Two-Tier Tab Suspension & Hibernation:**
  - **Tier 1 (Smart Delayed `ICoreWebView2_3::TrySuspend()`):** Freezes hidden background tabs at **0% CPU / 0% GPU** after the Eco profile's delay (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 0 s`), strictly sparing active, split-view, pinned, audible, internal, and `about:blank` tabs. Sub-25 ms resume.
  - **Tier 2 (Full Hibernation):** Destroys idle child WebViews completely (**0 MB renderer RAM**), keeping only ~2 KB of metadata in Rust until clicked.
- **Opera GX+ Resource Limiters (`crates/aether-app/src/limiter.rs` & CDP):**
  - **CPU Limiter:** Real Windows **Job Object** (`JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP`) capping browser CPU usage (10%–100%).
  - **RAM Limiter:** Progressive working-set trimming (`EmptyWorkingSet`), `SetMemoryUsageTargetLevel(LOW)`, and optional Hard Limit auto-hibernation of heaviest idle tabs.
  - **Network Limiter:** Real Chrome DevTools Protocol (`Network.emulateNetworkConditions`) download/upload KB/s throttling.
  - **One-Click Trim Memory & End Tab Process** directly from the Eco popover or Performance Task Manager.
- **Adaptive Eco Modes:** Live switching between **Performance**, **Balanced**, **Eco** (default), and **Ultra-Eco** profiles.
- **Aura Glass + Eco Chrome UI:** 27 granular split React contexts (`SettingsCoreContext`, `MetricsContext`, `ShieldStatsContext`, `OverlayCoreContext`, `TabsCoreContext`, `TabsRefContext`, etc.) + conditional popover mounting + Win32 `SetWindowRgn` cutout region clipping (`window:set-overlay-cutouts`) for live 60 FPS floating overlays, Aura Glass translucent `backdrop-filter` chrome surfaces with automatic `backdrop-filter: none` fallback under Eco/Ultra-Eco and `prefers-reduced-motion`, plus Spatial Studio / Unified Island / Zen Mode shells.
- **Aether-Scoped OS Telemetry (`sysinfo`):** Background polling scoped strictly to Aether host + tracked child WebView2 PIDs (`GetProcessInfos`), reporting real per-process & per-tab CPU/RAM with `< 0.05%` monitor overhead.

### Real Security & Privacy by Default
- **4-Engine Network Shield (`crates/aether-shield`):** Isolated `ad_engine`, `tracker_engine`, `malware_engine`, and `annoyance_engine` (`adblock-rust`) with `< 5 ms` binary snapshot cache, full third-party iframe (`subdocument`) blocking, built-in `$redirect` surrogates (`noopjs`, `1x1.gif`, `adsbygoogle`, `ima3.js`, `gpt.js`, etc.) with `204 No Content` fallback, and per-site Shield overrides.
- **Cosmetic CSS, Cookie Banner Dismissal & 37+ Scriptlets (`scriptlets.rs`):** All-frame injection (including iframes) covering YouTube ad cleaning, anti-adblock defusers, and cookie/annoyance hiding.
- **Safe Browsing, RFC 3492 IDN Homograph Guard & Popup Blocker:** Blocks malware/phishing domains, mixed-script/punycode spoofing, dangerous URI schemes (`javascript:`, `file:`, `vbscript:`, `ms-msdt:`, `search-ms:`, `data:text/html`), and non-user-initiated popups.
- **Default-On Anti-Fingerprinting, `Sec-GPC: 1`, DoH & WebRTC Hardening:** Deterministic all-frame Canvas (`toDataURL`/`toBlob`/`getImageData`), WebGL, and AudioContext noise; `Sec-GPC: 1` HTTP header; DNS-over-HTTPS (Cloudflare / Quad9 / Mullvad / NextDNS / AdGuard / Custom); `--webrtc-ip-handling-policy=disable_non_proxied_udp`; Privacy Sandbox disabled; WebView2 Tracking Prevention aligned with `blockThirdPartyCookies`.
- **Multi-Account Containers & Real Per-Origin Permissions:** Dedicated WebView2 data directories per workspace (`persist:personal`, `persist:work`, `persist:research`) plus ephemeral `private:ephemeral` storage with startup orphan sweep, persistent per-site permissions (`camera`, `microphone`, `geolocation`, `notifications`, `clipboard-read`, `media`, `openExternal`), selective Clear Browsing Data, and one-click **Panic Burn**.
- **Aether Tunnel (`crates/aether-tunnel`):** Built-in local HTTP/CONNECT proxy with constant-time Basic `Proxy-Authorization` (`407`), fail-closed DoH (`doh.rs`, `upstream.rs`), Fast Access DPI SNI splitting (`dpi.rs`), embedded Arti/Tor (`tor.rs`), custom upstream proxy support, HTTPS exit-IP probes, and strict SSRF/loopback/short-octal-hex IPv4/cloud-metadata defense (`security.rs`).
- **Hardened Pure-Rust Password Vault Pro (`crates/aether-vault`) & DPAPI Secrets:** 10-char minimum master password, `scrypt` (`log_n = 17` / `N = 131,072`, 32-byte salt), per-entry AES-256-GCM with AAD, whole-vault HMAC-SHA256 integrity MAC, auto v1→v2 migration, persistent `vault.lockout.json` brute-force lockout, monotonic idle auto-lock, full `zeroize` on lock/drop, **RFC 6238 TOTP 2FA Authenticator**, **CSPRNG Password Generator**, **Password Health & Breach Checks** (`vault:check-breaches`), **DPAPI** encrypted `aiApiKey` in `settings.json` (`crates/aether-core/src/secrets.rs`), and native Win32 clipboard scrubbing (`clipboard:*`).
- **Hardened Downloads & Native Self-Updater (`updater.rs`, `installer.rs`):** SSRF-checked URLs, sanitized filenames, streaming `sha2` SHA-256 verification, NTFS Mark-of-the-Web (`Zone.Identifier`) tagging, safe `ShellExecuteW` launch/Explorer reveal, plus single-handle `FILE_SHARE_READ` TOCTOU-safe self-updates verified against `SHA256SUMS.txt` (`updater:*`, `app:install-*`).
- **Transparency Note on Network Requests:** Aether collects **zero telemetry or analytics**. The only automatic background network request is optional community filter list updates (EasyList, EasyPrivacy, uBlock, AdGuard Turkish, Peter Lowe — bounded to 15 MiB with ETag/304 caching and atomic disk writes), plus any user-initiated Translation or AI Assistant API call.

### Power-User Productivity & Standout Tools
- **Opera-Style Sidebar Apps & Privacy-First AI Assistant:** Collapsible Sidebar Apps rail (WhatsApp, Telegram, Discord, ChatGPT, or custom web apps) alongside a built-in **AI Assistant** supporting **Local Ollama (100% private)** or BYOK (OpenAI-compatible / Anthropic Claude / Custom) with one-click **Summarize Current Page**.
- **Global Media & PiP Hub:** Control Play/Pause, Mute/Unmute, Picture-in-Picture, Jump-to-Tab, Pause All, and Mute All across all workspaces.
- **Page Snapshot (Visible & Full-Page CDP Screenshots):** Instant preview, Copy PNG to Clipboard, and Save PNG.
- **Firefox-Grade Reader View + TTS Read Aloud:** XSS-safe structured block renderer (zero `dangerouslySetInnerHTML`), Serif/Sans/Mono/Dyslexic typography, line-height/width/theme controls, and Web Speech API **Read Aloud** (0.75x–2x speed).
- **1-Click Browser Data Importer (`crates/aether-core/src/importer.rs`):** Detect and import bookmarks/profiles from **Chrome, Edge, Brave, Opera, Opera GX, and Firefox** without locking open browsers.
- **Modern Tab Architecture:** Horizontal & Vertical Tabs (`Alt+Shift+V`), **Tab Groups**, **Auto Tab Islands**, **Pinned Tabs**, resizable **Split View (`Ctrl+\`)**, **Visual Tab Switcher (`Ctrl+Shift+Y`)**, **Mouse Gestures**, **Site Boosts**, **Focus Timer**, **Quick Notes**, **Reading List**, **Saved Sessions & Crash Recovery**, and 5 instant UI languages (`TR`, `EN`, `DE`, `FR`, `ES`).

---

## Cargo Workspace & Project Structure

```text
aether-browser/
├── Cargo.toml                           # Rust Cargo workspace root
├── vite.config.ts                       # Pure Vite build -> out/renderer/ (zero Electron)
├── crates/
│   ├── aether-core/                     # Pure-Rust browser engine logic
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── models/                  # CamelCase Serde models (data, security, settings, tabs, telemetry)
│   │       ├── storage/                 # 250ms debounced async atomic JSON writer + crash sentinel
│   │       ├── secrets.rs               # DPAPI encrypted aiApiKey storage in settings.json
│   │       ├── hibernation.rs           # Smart TrySuspend, Hibernation & RAM-limit selection
│   │       ├── importer.rs              # 1-click Chrome/Edge/Brave/Opera/GX/Firefox importer
│   │       ├── layout.rs                # Deterministic Split View & content bounds geometry
│   │       ├── omnibox.rs               # URL/domain/custom engines/bangs + safe calculator
│   │       └── telemetry.rs             # Aether-PID-scoped sysinfo telemetry
│   ├── aether-shield/                   # 4-engine adblock-rust Shield & Privacy engine
│   │   ├── filters/                     # Bundled EasyList, EasyPrivacy, Malware, Annoyances, Cosmetic, TR
│   │   └── src/
│   │       ├── lib.rs                   # 4-engine facade & surrogates
│   │       ├── cosmetic.rs              # Domain cosmetic CSS rules
│   │       ├── scriptlets.rs            # 37+ uBO/Brave scriptlets, YouTube cleaner, all-frame Anti-FP
│   │       ├── snapshot.rs              # < 5 ms binary snapshot cache
│   │       ├── threat.rs                # Safe Browsing, IDN homograph & view-source/file guards
│   │       └── updater.rs               # SSRF-safe 5-hop HTTPS redirect, 15 MiB ETag/304 updater
│   ├── aether-tunnel/                   # Local HTTP/CONNECT proxy, DoH, DPI bypass & embedded Tor
│   │   ├── tests/                       # Integration tests
│   │   └── src/
│   │       ├── lib.rs                   # Tunnel supervisor & HTTPS exit-IP probes
│   │       ├── proxy.rs                 # Local HTTP/CONNECT server + constant-time Basic auth (407)
│   │       ├── doh.rs                   # Fail-closed DNS-over-HTTPS resolver
│   │       ├── dpi.rs                   # Fast Access DPI SNI splitting
│   │       ├── tor.rs                   # Embedded Arti/Tor client & circuit rotation
│   │       ├── upstream.rs              # Custom upstream proxy & fail-closed DoH dialer
│   │       └── security.rs              # Short/octal/hex IPv4, self-loop & cloud metadata defense
│   ├── aether-vault/                    # Hardened pure-Rust Password Vault Pro
│   │   └── src/
│   │       ├── lib.rs                   # Vault API, vault.lockout.json, monotonic auto-lock, v1->v2 migration
│   │       ├── crypto.rs                # AES-256-GCM + AAD + scrypt (N=2^17) + HMAC-SHA256 + zeroize
│   │       └── totp.rs                  # RFC 6238 TOTP 2FA generator
│   └── aether-app/                      # Native Windows host binary (aether-browser.exe)
│       ├── build.rs                     # WebView2Loader staging + MSVC rc.exe (windres fallback) icon embed
│       └── src/
│           ├── main.rs                  # Entry point & CLI dispatch
│           ├── app_runtime.rs           # tao event loop orchestration
│           ├── assets.rs                # rust-embed aether://localhost protocol + strict CSP
│           ├── browser/                 # Modular Container, Tab/Split & IPC routers (incl. ipc_tunnel, ipc_vault, ipc_security, ipc_media_ai)
│           ├── compositor.rs            # Window composition & overlay layering
│           ├── events.rs                # Custom UserEvent bus between background threads & UI loop
│           ├── event_dispatch.rs        # Window & tray event dispatcher
│           ├── installer.rs             # Windows per-user installer, shortcuts & registry registration
│           ├── instance_bootstrap.rs    # Single-instance mutex & startup CLI handoff
│           ├── limiter.rs               # Win32 Job Object CPU cap, EmptyWorkingSet, MOTW, ShellExecuteW
│           ├── locale_strings.rs        # Native OS UI localized strings
│           ├── translator.rs            # In-place page & snippet translator (with Private-mode guards)
│           ├── updater.rs               # Native GitHub Releases checker & FILE_SHARE_READ TOCTOU-safe updater
│           ├── user_event_dispatch.rs   # Typed UserEvent dispatcher
│           ├── user_event_ops.rs        # Async UserEvent operation handlers
│           ├── webview2_hooks/          # Modular WebView2 COM hooks (Shield, Certs, Permissions, CDP, Media, Reader)
│           ├── window_manager.rs        # Multi-window manager
│           └── window_subclass.rs       # Win32 HWND subclassing
├── src/
│   ├── shared/                          # Canonical TypeScript types, IPC channels (tunnel:*, updater:*, app:install-*, clipboard:*, vault:change-master-password, vault:check-breaches, workspace-scoped history:delete-domain) & constants (v2.6.8)
│   └── renderer/                        # React 19 + Pure Vite + Tailwind Aura Glass + Eco Chrome UI
│       └── src/
│           ├── App.tsx                  # Split-context shell, shortcuts, gestures, conditional overlays
│           ├── store/                   # 27 granular split React contexts (contexts.ts, auxiliaryProviders.tsx, useBrowserStore.tsx)
│           ├── services/aetherClient.ts # Native WebView2 JSON-RPC bridge + standalone preview fallback
│           ├── i18n/                    # 5-locale (TR/EN/DE/FR/ES) instant i18n
│           └── components/
│               ├── pages/               # NewTab, Performance, Vault, Settings, History, Bookmarks, Downloads
│               ├── panels/              # AiAssistantPanel, QuickNotesPanel, ReadingListPanel
│               ├── popovers/            # Shield, Eco, SiteInfo, Workspace, MediaHub, Screenshot, Menu
│               └── *.tsx                # Titlebar, Toolbar, Omnibox, Tabs, ReaderOverlay, CommandPalette, Modals
├── tests/                               # Vitest test suite (shared contracts, aetherClient, format/theme, i18n parity)
├── docs/                                # PRD, Architecture, Security & Performance documentation
└── package.json
```

---

## Prerequisites

- **OS:** Windows 10 / 11 (x64) with **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11).
- **Rust:** `rustup` / `cargo` with **`stable-x86_64-pc-windows-msvc`** and Visual Studio Build Tools + Windows 10/11 SDK (`rc.exe` is auto-discovered by `build.rs`; `windres` is supported as a GNU fallback).
- **Node.js & pnpm:** Node.js v22+ and `pnpm` v10+ (for building `out/renderer/`).

> **Windows PowerShell PATH Tip:** If `cargo` or `pnpm` is not on your default shell `PATH`, prepend them before running commands:
> ```powershell
> $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:APPDATA\npm;$env:PATH"
> ```

---

## Installation (Windows)

Each GitHub Release ships both an end-user installer and a portable single-file binary:

- **Windows Installer (Recommended):** `aether-browser-vX.Y.Z-windows-x64-setup.exe` — Standard Inno Setup wizard (supports per-user install without admin rights, Start Menu Search, Desktop shortcut, Installed Apps uninstaller, and Windows Default Web Browser registration).
- **Portable Binary:** `aether-browser-vX.Y.Z-windows-x64.exe` — Runs directly with zero installation; you can also install & register it on Windows at any time via **Settings → About → Windows Installation** or by passing `--install` / `--install-silent`.

---

## Build, Test & Run Commands

```powershell
# 1. Install frontend dependencies & build the React Chrome UI bundle (out/renderer/)
#    (Required before compiling aether-app, which embeds out/renderer/ via rust-embed)
pnpm install
pnpm build:renderer

# 2. Run frontend TypeScript check & Vitest unit test suite
pnpm typecheck
pnpm test

# 3. Run all Rust unit & integration tests + strict Clippy across the Cargo workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# 4. Build & launch the native Windows release binary (~27–29 MB)
cargo build --release
.\target\release\aether-browser.exe
```

---

## Keyboard Shortcuts

All shortcuts work consistently whether focus is in the Chrome UI (`App.tsx`) or inside a web page (`webview2_hooks/`):

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+T` | Open new tab |
| `Ctrl+N` | Open new window |
| `Ctrl+W` / `Ctrl+F4` | Close active tab |
| `Ctrl+Shift+T` | Reopen last closed tab |
| `Ctrl+Shift+N` | Open new Private tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / Previous tab |
| `Ctrl+1` – `Ctrl+9` | Switch to tab by position (`Ctrl+9` = last tab) |
| `Ctrl+M` | Mute / Unmute active tab |
| `Ctrl+Shift+A` | Search open & recently closed tabs |
| `Ctrl+Shift+Y` | Visual Tab Switcher |
| `Ctrl+Shift+E` | Hibernate all inactive tabs |
| `Ctrl+L` / `Alt+D` / `F6` | Focus Omnibox (address bar) |
| `Ctrl+E` | Focus Web Search in Omnibox |
| `Ctrl+Shift+C` | Copy Clean URL (tracking parameters stripped) |
| `Ctrl+K` / `Ctrl+Shift+P` | Open Command Palette |
| `Ctrl+F` | Find in Page |
| `Ctrl+G` / `Ctrl+Shift+G` | Find Next / Find Previous match |
| `Ctrl+\` | Toggle Split View |
| `Ctrl+B` | Toggle Right Sidebar |
| `Ctrl+Shift+B` | Toggle Bookmarks Bar |
| `Alt+Shift+V` | Toggle Horizontal / Vertical tab layout |
| `Alt+Z` | Toggle Zen Mode |
| `Ctrl+Alt+R` | Toggle Reader Mode (with Read Aloud TTS) |
| `Ctrl+Shift+U` | Open Aether Shield Popover |
| `Ctrl+Shift+S` | Open Page Snapshot / Screenshot Popover |
| `Ctrl+D` | Bookmark current page |
| `Ctrl+Shift+O` | Open Bookmarks |
| `Ctrl+H` | Open History |
| `Ctrl+J` | Open Downloads |
| `Ctrl+,` | Open Settings |
| `Ctrl+Shift+Delete` | Open Clear Browsing Data modal |
| `Ctrl+R` / `F5` | Reload active tab |
| `Ctrl+Shift+R` / `Ctrl+F5` | Hard reload (bypass cache) |
| `Alt+Left` / `Alt+Right` | Navigate Back / Forward |
| `Alt+Home` | Go Home |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom In / Zoom Out / Reset Zoom |
| `Ctrl+P` | Print / Export to PDF |
| `Ctrl+U` | View Page Source |
| `F11` | Toggle Fullscreen |
| `F12` / `Ctrl+Shift+I` | Toggle Developer Tools |
| `Escape` | Dismiss active modal/popover/Find bar or stop loading |

---

## Documentation

- [Product Requirements Document (PRD)](docs/PRD.md) — v2.6.8 Native Rust + WebView2 vision, quantitative targets, complete feature matrix, and release milestones.
- [System Architecture](docs/ARCHITECTURE.md) — Native Rust + WebView2 multi-process model, exact Cargo workspace layout (incl. `aether-tunnel`), JSON-RPC IPC contract, persistence schemas, and Mermaid state machines.
- [Security Architecture & Threat Model](docs/SECURITY.md) — v2.6.8 STRIDE threat model, WebView2 AppContainer & container isolation, 4-engine `adblock-rust` + scriptlets + `aether-tunnel` + IDN guard, authenticated WebMessage bridge, TOCTOU-safe updater, DPAPI secrets, and hardened pure-Rust Vault Pro.
- [Performance Optimization Blueprint](docs/PERFORMANCE.md) — Delayed `TrySuspend()` + Hibernation governance, Win32 Job Object CPU / RAM / CDP Network Limiters, `< 5 ms` binary filter cache, debounced async storage, Aether-scoped telemetry, and Aura Glass + Eco split-context React UI.
