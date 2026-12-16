# Aether Browser (v2.9.2)

**A next-generation, low-overhead, security-hardened native Windows web browser** built with **Rust (`tao` + `wry` + `webview2-com`)**, **System WebView2**, Brave's **`adblock-rust`**, **`aether-tunnel` (DoH / DPI bypass / embedded Arti Tor IP Tunnel)**, **pure-Rust Vault Pro (TPM-CNG Windows Hello + BYOS E2EE Sync)**, and an **Aura Glass + Eco** **React 19 + TypeScript + Pure Vite 6 + Tailwind** Chrome UI.

> **19.71 MB native release binary · 66-file / 1.75 MB embedded UI bundle · ~1.0–1.16 s cold boot (137.9 ms warm OS cache) · 54.89 MB Host WS / 433.74 MB Total WS across 7 processes on `aether://newtab` · 873 / 873 automated tests + 4 libFuzzer targets + 8/8 UI E2E checks · 4-engine `adblock-rust` · GX+ CPU/RAM/Network Limiters · EcoQoS + Condvar governance · Pure-Rust Vault Pro + TPM-CNG Hello + BYOS E2EE Sync.**

---

## Why Aether v2 Replaced Electron with Native Rust + WebView2

| Metric | Electron (v1, Purged) | Native Rust + WebView2 (v2.9.2 Measured) |
| :--- | :--- | :--- |
| **Host Runtime** | Node.js + V8 + Bundled Chromium | Pure compiled Rust (`aether-browser.exe`) |
| **Frontend Bundler** | `electron-vite` + `electron` (~300 MB dev bloat) | **Pure Vite 6** (`vite.config.ts` → `out/renderer/`: **66 files, 1.75 MB**, zero Electron deps) |
| **Release Binary Size** | ~180–220 MB | **19.71 MB** (`target/release/aether-browser.exe`, LTO fat + `opt-level = "z"` / hot-crate `3` + symbol strip) |
| **Boot Latency (`aether://newtab`)** | Multi-second Electron/Chromium startup | **~1.0–1.16 s** cold visible HWND boot (**137.9 ms** warm OS cache) |
| **Idle Memory (`aether://newtab`, 6 s settle)** | ~180–300 MB host + private Chromium | **7 processes** (`1` host + `6` `msedgewebview2.exe`), **54.89 MB Host WS** / **433.74 MB Total WS** (`475.74 MB` Private Bytes; two WebView2 environments: `persist:chrome` + `persist:personal`) |
| **Background Tab Governance** | JS/Chromium throttling only | **Event-driven `Condvar` ticker** + **`TrySuspend()`** (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 5 s`) + **Windows EcoQoS** + **CDP `HeapProfiler.collectGarbage`** + **Tier 2 Hibernation (0 MB renderer RAM)** |
| **Ad & Tracker Blocking** | JS domain matcher | **4-Engine `adblock-rust`** + `$redirect` surrogates + built-in-only `TRUSTED_SCRIPTLET_PERMISSION` scriptlets + fast warm binary snapshot cache |
| **Password Vault & Sync** | Node `crypto` | **Pure-Rust Vault v2 (`scrypt log_n=17`, AES-256-GCM + AAD, whole-vault HMAC-SHA256, `zeroize`) + Windows Hello v2 TPM-CNG / DPAPI + BYOS E2EE Sync** |

> **Honest Footprint Note:** Idle Total Working Set on `aether://newtab` sits at **433.74 MB** today because the browser maintains two WebView2 environments (`persist:chrome` for the isolated React 19 Chrome UI + `persist:personal` for web content). Reaching **< 500 ms** cold boot and **< 250 MB** idle RAM awaits **PRD-03 Phases 3.1–3.4** replacing the Chrome UI WebView2 with native Direct2D/DirectComposition rendering (`crates/aether-shell-native` currently implements the Phase 3.0 geometry/DWM policy/hit-test foundation only).

---

## Key Features

### Low-Overhead Engine, EcoQoS & GX+ Resource Limiters
- **Two-Tier Tab Suspension & Hibernation:**
  - **Tier 1 (`ICoreWebView2_3::TrySuspend()`):** Freezes hidden background tabs after the active Eco policy delay (**`Balanced: 30 s`**, **`Eco: 10 s`**, **`Ultra-Eco: 5 s`**; disabled in `Performance`), strictly sparing active, split-view, pinned, audible, loading, internal (`aether://`), and `about:blank` tabs. Sub-25 ms `Resume()`.
  - **Tier 2 (Full Hibernation):** Destroys idle child WebViews completely (**0 MB renderer RAM**, 0 OS PIDs), keeping only lightweight tab metadata in Rust until clicked.
- **Event-Driven `Condvar` Ticker & Real Windows EcoQoS:**
  - Background orchestration uses an adaptive **`Condvar` ticker** (**120 ms** dirty / **2 s** active telemetry / **20 s** background-tab / **60 s** single-tab idle — zero 4 Hz busy polling).
  - Background/suspended tab renderers receive real Windows **EcoQoS** (`SetProcessInformation` `ProcessPowerThrottling` ExecutionSpeed + `BELOW_NORMAL_PRIORITY_CLASS`), safe PID-filtered working-set trimming (`trim_process_memory_filtered`), and CDP **`HeapProfiler.collectGarbage`** when `aggressiveGc` is enabled.
- **Opera GX+ Resource Limiters (`crates/aether-app/src/limiter.rs` & CDP):**
  - **CPU Limiter:** Real Windows **Job Object** (`JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP`) capping browser CPU usage (10%–100%).
  - **RAM Limiter:** Progressive PID-filtered working-set trimming (`EmptyWorkingSet`), `SetMemoryUsageTargetLevel(LOW)`, and optional Hard Limit auto-hibernation of heaviest idle tabs.
  - **Network Limiter:** Real Chrome DevTools Protocol (`Network.emulateNetworkConditions`) download/upload KB/s throttling.
  - **One-Click Trim Memory & End Tab Process** directly from the Eco popover or Performance Task Manager.
- **Aura Glass + Eco 29-Context Chrome UI:**
  - **29 granular split React contexts** (`src/renderer/src/store/contexts.ts`, including `TabMetricsContext` and `BookmarksActionsContext`, plus `ApiContext`, `I18nContext`, and compatibility wrappers) decouple high-frequency telemetry (`event:tab-metrics-updated`) from chrome trees, eliminating 9-component re-render storms.
  - **`aether-chrome://localhost/favicon/<hash>` LRU Protocol Cache:** A bounded 256-entry LRU cache in `assets.rs` replaces base64 favicon JSON churn over IPC.
  - **Eco Motion Discipline:** Visual micro-transitions remain active in `Balanced` and `Eco`; full motion-kill (`.eco-reduced-motion`) is reserved strictly for **`Ultra-Eco`** and `@media (prefers-reduced-motion: reduce)`.
  - **Win32 Cutouts & Native Occlusion:** `OverlayCutoutSync` + `SetWindowRgn` cutout clipping (`window:set-overlay-cutouts`) keeps floating overlays crisp over 60 FPS video; native Chromium **`CalculateNativeWinOcclusion`** is restored (not disabled), and `StrictOriginIsolation` is opt-in (`false` by default).
- **Honest Aether-Scoped Telemetry (`sysinfo`):** Background worker (`telemetry_worker.rs`) scopes `sysinfo` refreshes strictly to Aether's host PID and its own tracked WebView2 child PIDs (`GetProcessInfos`). Reported GPU % reflects Chromium `--type=gpu-process` CPU usage (not DXGI shader/VRAM utilization), and memory/CPU savings counters are explicitly labeled as estimates (`Est. RAM Saved`).

### Real Security & Privacy by Default
- **4-Engine Network Shield (`crates/aether-shield`):** Isolated `ad_engine`, `tracker_engine`, `malware_engine`, and `annoyance_engine` (`adblock-rust`) with fast warm binary snapshot metadata verification, off-thread filter recompilation, third-party iframe (`subdocument`) blocking, built-in `$redirect` surrogates (`noopjs`, `1x1.gif`, `adsbygoogle`, `ima3.js`, `gpt.js`, etc.) with `204 No Content` fallback, and per-site Shield overrides.
- **Built-In-Only Scriptlets & Zero Page-Visible Globals (`scriptlets.rs`):** Remote and custom filter lists are stripped of **`TRUSTED_SCRIPTLET_PERMISSION`** (restricted exclusively to bundled built-in lists). All-frame cosmetic CSS, cookie banner dismissal, and anti-fingerprinting inject with **zero page-visible `window.__aether*` JS globals** (using `WeakSet`/`WeakMap` and non-registered `Symbol()`), normalized `WEBGL_debug_renderer_info` spoofing, deterministic Canvas/AudioContext jitter, and `Sec-GPC: 1`.
- **Safe Browsing, SmartScreen Default-On, Tracking Prevention & IDN Guard:** Blocks malware/phishing domains, RFC 3492 punycode/mixed-script/brand homographs, dangerous URI schemes (`javascript:`, `file:`, `vbscript:`, `ms-msdt:`, `search-ms:`, `data:text/html`), and non-user-initiated popups. Offline Chrome UI (`persist:chrome`) strips Edge SmartScreen/WebOOUI/Privacy Sandbox bloat, while web tabs keep **SmartScreen default-on (opt-out)** (`smartscreenEnabled: true`) and map real WebView2 Tracking Prevention (`STRICT` / `BALANCED` / `NONE`).
- **Multi-Account Containers & Real Per-Origin Permissions:** Dedicated WebView2 data directories per workspace (`persist:personal`, `persist:work`, `persist:research`) plus ephemeral `private:ephemeral` storage with startup orphan sweep, persistent per-site permissions, selective Clear Browsing Data, and one-click **Panic Burn**.
- **Aether Tunnel (`crates/aether-tunnel`):** Local HTTP/CONNECT proxy with `subtle::ConstantTimeEq` Basic `Proxy-Authorization` (`407` + failure rate limiting), **`BasicAuthenticationRequested` gated on BOTH `uri_matches_local_proxy` (`127.0.0.1:<port>`) AND `auth_realm`**, persistent HTTP/1.1 keep-alive TLS DoH pool (`DohConnPool`, max 4 idle streams/endpoint, 45 s TTL), 64 KiB proxy relay buffers (`flush_per_chunk` only on Tor `DataStream`), Fast Access DPI SNI splitting, embedded Arti/Tor **IP Tunnel** with first-party circuit isolation (`X-Aether-First-Party`), OS clearnet DNS skipped whenever any proxy is active (`X-Aether-No-Lan: 1`), and strict SSRF/Teredo/short-octal-hex IPv4/cloud-metadata defense.
- **Hardened Pure-Rust Vault v2, TPM-CNG Windows Hello & NTFS DACLs (`crates/aether-vault`, `vault_hello.rs`):**
  - Vault v2 enforces a 10-char minimum master password, `scrypt` (`log_n = 17` prod / `12` test, 32-byte salt), per-entry AES-256-GCM + AAD, whole-vault HMAC-SHA256, monotonic idle auto-lock, and `zeroize` on lock/drop, plus **RFC 6238 TOTP**, **CSPRNG Password Generator**, **Password Health**, and **HIBP k-anonymity breach checks**.
  - **Windows Hello v2 (`vault.hello.json`):** Hardware-backed **TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP) with DPAPI fallback (`protection: "tpm-cng" | "dpapi-fallback"`), CredUI **`EqualSid`** caller verification, and 1-click unlock right inside **`PasswordPopover`**.
  - **Lockout & Disk Hardening:** `vault.lockout.json` MAC is bound to a **DPAPI-sealed local pepper + vault header tag**, and protected **NTFS user-only DACLs** (`harden_path_user_only_acl`) guard the profile directory and sensitive files alongside DPAPI-encrypted `aiApiKey` (`secrets.rs`).
- **Hardened Downloads & Ed25519-Verified Self-Updater (`updater.rs`, `downloads.rs`):** Download URLs are restricted to `https://`, `http://`, `blob:`, and `data:`, with sanitized filenames, streaming SHA-256 verification, NTFS Mark-of-the-Web (`Zone.Identifier`), and safe `ShellExecuteW` launch. Self-updates enforce `FILE_SHARE_READ` single-handle verification, `SHA256SUMS.txt` checks, **`ed25519-dalek::verify_strict`** detached signature verification (with compile-time `require-release-signing` / `AETHER_REQUIRE_RELEASE_SIGNING=1` enforcement option), and `security:get-audit` reporting live runtime booleans (`ed25519KeyConfigured`, `authenticodeSigned`, `helloHardwareBacked`, `smartscreenEnabled`, `strictTrackingPrevention`, `strictOriginIsolation`).
- **Deterministic Multi-Device BYOS E2EE Sync (`crates/aether-core/src/sync.rs`):** Zero-knowledge `SyncEnvelope` v1 (`scrypt` + HKDF-SHA256 + AES-256-GCM + HMAC-SHA256) with LWW + Tombstone CRDT sync across `.aethersync` bundles and SSRF-guarded BYOS HTTPS servers for **Bookmarks**, **Settings** (excluding local DPAPI secrets), **Workspaces** (excluding Private), **Reading List**, **History**, **Open Tabs**, and the **already-encrypted `vault.enc.json` ciphertext envelope**.
- **Transparency Note on Network Requests:** Aether collects **zero analytics or telemetry**. Background requests are limited to optional filter list updates (`15 MiB` cap, ETag/304) and optional GitHub Releases update checks (`autoCheckUpdates`), plus explicit user-triggered BYOS Sync, HIBP k-anonymity checks, AI requests, or Translation (with an explicit external-translation privacy notice before sending page text).

### Productivity, Onboarding & UX
- **3-Step Onboarding Wizard & OS Locale Detection:** `OnboardingModal.tsx` guides first-run setup (Language & Welcome, Theme & Chrome Shell, Browser Import), initialized via Windows **`GetUserDefaultUILanguage`** across **5 locales (`EN`, `TR`, `DE`, `FR`, `ES`) at 100% key parity**.
- **Streaming Privacy-First AI Assistant (`ai:chat-stream` & `ai:cancel`):** Real-time token streaming from Local Ollama (100% private) or BYOK (OpenAI / Anthropic / Custom) with one-click **Summarize Current Page** and instant cancellation.
- **Multi-Profile Browser Data Importer (`crates/aether-core/src/importer.rs`):** Detects `Default` + `Profile 1..N` across Chrome, Edge, Brave, Opera, Opera GX, Vivaldi, and Firefox (bookmarks, history, and **CSV import** for browser passwords).
- **Cross-Frame & Shadow-DOM Find-in-Page:** CSS Custom Highlight API search supporting up to **5,000 matches** across open `shadowRoot` and same-origin `iframe` documents.
- **Modern Tab & Productivity Suite:** Horizontal & Vertical Tabs (`Alt+Shift+V`), **Tab Groups**, **Auto Tab Islands**, **Pinned Tabs**, resizable **Split View (`Ctrl+\`)**, **Visual Tab Switcher (`Ctrl+Shift+Y`)**, **Global Media & PiP Hub**, **Page Snapshot (Visible / Region / Full-Page CDP)**, **Reader View + TTS Read Aloud**, **Mouse Gestures**, **Site Boosts**, **Focus Timer**, **Quick Notes**, **Reading List**, **Saved Sessions & Crash Recovery**, and **Spatial Studio / Unified Island / Classic / Zen Mode** shells.

---

## Honest Scope & Known Limitations (v2.9.2)

- **Platform:** Windows 10 / 11 (`x64`, `stable-x86_64-pc-windows-msvc`) only.
- **Code Signing:** Commercial Authenticode certificate acquisition is pending; `.github/workflows/release.yml` includes optional `WINDOWS_SIGN_PFX` signing scaffolding, and un-signed community builds report `authenticodeSigned: false` in `security:get-audit`.
- **No Hosted Cloud Sync:** E2EE Sync supports local `.aethersync` file bundles and Bring-Your-Own-Server (BYOS) HTTPS endpoints only; Aether operates no hosted sync cloud or account server.
- **No Chrome / WebExtensions Runtime:** MV3 (`chrome.*`) browser extensions are not supported; built-in `aether-shield`, scriptlets, Site Boosts, and Sidebar Apps cover core customization and adblocking workflows.
- **Tor Mode Scope:** Embedded Arti/Tor operates as an **IP Tunnel** with first-party circuit isolation (`X-Aether-First-Party`); `.onion` hidden services (`tor-hsclient`) and pluggable transports/bridges (obfs4/Snowflake) are not supported.
- **v3.0 Native Shell Status:** `crates/aether-shell-native` is currently **Phase 3.0 foundation only** (geometry, DWM policy, hit-testing, theme tokens, frame benchmark harness). Live browser chrome still renders in the isolated `persist:chrome` React 19 WebView2 (`~433.74 MB` idle Total WS) until PRD-03 Phases 3.1–3.4 land.

---

## Cargo Workspace & Project Structure

```text
aether-browser/
├── Cargo.toml                           # Rust Cargo workspace root (v2.9.2, 6 crates)
├── vite.config.ts                       # Pure Vite 6 build -> out/renderer/ (66 files, 1.75 MB)
├── crates/
│   ├── aether-core/                     # Pure-Rust browser engine logic
│   │   ├── tests/adversarial_regression.rs
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── models/                  # CamelCase Serde models (data, security, settings, tabs, telemetry)
│   │       ├── storage/                 # 250ms debounced async atomic JSON writer + crash sentinel + O(1) history
│   │       ├── secrets.rs               # DPAPI secrets + protected NTFS user-only DACLs (harden_path_user_only_acl)
│   │       ├── sync.rs                  # Zero-knowledge BYOS E2EE Sync (Bookmarks/Settings/Workspaces/ReadingList/History/OpenTabs/Vault ciphertext)
│   │       ├── hibernation.rs           # Smart TrySuspend, Hibernation & RAM-limit selection
│   │       ├── importer.rs              # Multi-profile (Default + Profile 1..N) Chromium/Firefox + CSV password importer
│   │       ├── layout.rs                # Deterministic Split View & content bounds geometry
│   │       ├── net.rs                   # Shared PUBLIC_SUFFIXES, IP/CIDR/SSRF & host normalization helpers
│   │       ├── omnibox.rs               # URL/domain/custom engines/bangs + safe calculator
│   │       └── telemetry.rs             # Aether-PID-scoped sysinfo telemetry
│   ├── aether-shield/                   # 4-engine adblock-rust Shield & Privacy engine
│   │   ├── filters/                     # Bundled EasyList, EasyPrivacy, Malware, Annoyances, Cosmetic, TR
│   │   ├── tests/adversarial_threat.rs
│   │   └── src/
│   │       ├── lib.rs                   # 4-engine facade, surrogates & off-thread filter recompilation
│   │       ├── cosmetic.rs              # Domain cosmetic CSS rules
│   │       ├── scriptlets.rs            # Built-in TRUSTED_SCRIPTLET_PERMISSION scriptlets, zero window.__aether*, Anti-FP
│   │       ├── snapshot.rs              # Fast binary snapshot cache with metadata verification
│   │       ├── threat.rs                # Safe Browsing, IDN homograph & view-source/file guards
│   │       └── updater.rs               # SSRF-safe 5-hop HTTPS redirect, 15 MiB ETag/304 updater (X-Aether-No-Lan: 1)
│   ├── aether-tunnel/                   # Local HTTP/CONNECT proxy, DoH, DPI bypass & embedded Tor IP Tunnel
│   │   ├── tests/integration_tests.rs
│   │   └── src/
│   │       ├── lib.rs                   # Tunnel supervisor & HTTPS exit-IP probes
│   │       ├── proxy.rs                 # Local HTTP/CONNECT server, 64 KiB relay buffers, constant-time 407 auth + rate limit
│   │       ├── doh.rs                   # Fail-closed DoH resolver + persistent HTTP/1.1 TLS DohConnPool
│   │       ├── dpi.rs                   # Fast Access DPI SNI splitting
│   │       ├── tor.rs                   # Embedded Arti/Tor IP Tunnel & X-Aether-First-Party circuit isolation
│   │       ├── upstream.rs              # Custom upstream proxy & fail-closed DoH dialer
│   │       └── security.rs              # Short/octal/hex IPv4, Teredo, self-loop & cloud metadata defense
│   ├── aether-vault/                    # Hardened pure-Rust Password Vault Pro (v2)
│   │   ├── tests/adversarial_envelope.rs
│   │   └── src/
│   │       ├── lib.rs                   # Vault API, DPAPI-pepper-bound vault.lockout.json MAC, monotonic auto-lock, v1->v2
│   │       ├── crypto.rs                # AES-256-GCM + AAD + scrypt (log_n=17) + HMAC-SHA256 + zeroize
│   │       └── totp.rs                  # RFC 6238 TOTP 2FA generator
│   ├── aether-shell-native/             # Phase 3.0 Native Rust Chrome Shell foundation (geometry, DWM, hit-test, theme, bench)
│   │   └── src/
│   │       ├── lib.rs, layout.rs, hit_test.rs, compositor.rs, theme.rs, bench.rs
│   └── aether-app/                      # Native Windows host binary (aether-browser.exe — 19.71 MB)
│       ├── Cargo.toml                   # Features: `require-release-signing`
│       ├── build.rs                     # WebView2Loader staging + MSVC rc.exe (windres fallback) icon embed
│       └── src/
│           ├── main.rs                  # Entry point, CLI dispatch & adaptive Condvar background ticker
│           ├── app_runtime.rs           # tao event loop orchestration & Condvar wakeup
│           ├── assets.rs                # rust-embed aether-chrome://localhost + strict CSP + 256-entry favicon LRU cache
│           ├── browser/                 # Modular Container, Tab/Split, Suspension/EcoQoS, Telemetry worker & IPC routers (incl. ipc_sync)
│           ├── compositor.rs            # Native DWM Mica/corner/GDI brush compositor
│           ├── events.rs                # Custom UserEvent bus
│           ├── event_dispatch.rs        # Window & tray event dispatcher
│           ├── installer.rs             # Windows per-user installer, shortcuts & registry registration
│           ├── instance_bootstrap.rs    # Single-instance named pipe (user-only DACL) & CLI handoff
│           ├── limiter.rs               # Win32 Job Object CPU cap, EcoQoS, PID-filtered EmptyWorkingSet, MOTW, ShellExecuteW
│           ├── locale_strings.rs        # Native OS UI localized strings (GetUserDefaultUILanguage)
│           ├── translator.rs            # In-place page & snippet translator + streaming AI client
│           ├── updater.rs               # GitHub Releases checker, FILE_SHARE_READ TOCTOU-safe & ed25519-dalek::verify_strict updater
│           ├── vault_hello.rs           # Windows Hello v2 TPM-CNG (MS_PLATFORM_CRYPTO_PROVIDER) + DPAPI fallback + EqualSid
│           ├── user_event_dispatch.rs   # Typed UserEvent dispatcher
│           ├── user_event_ops.rs        # Async UserEvent operation handlers
│           ├── webview2_hooks/          # Modular WebView2 COM hooks (Shield, Certs, Permissions, 5,000-match Find, CDP GC, Cutouts)
│           ├── window_manager.rs        # Multi-window manager (isolated persist:chrome + workspace WebContexts)
│           └── window_subclass.rs       # Win32 HWND subclassing
├── fuzz/                                # 4 cargo-fuzz / libFuzzer targets + corpora (net_ssrf, omnibox, shield_threat, vault_envelope)
├── scripts/                             # ui-e2e-gate.ps1 (8/8 Windows UI E2E checks) & sign-release-ed25519.mjs
├── src/
│   ├── shared/                          # Canonical TS types, IPC contracts & constants (APP_VERSION 2.9.2)
│   └── renderer/                        # React 19 + Pure Vite 6 + Tailwind Aura Glass + Eco Chrome UI
│       └── src/
│           ├── App.tsx                  # Split-context shell, shortcuts, gestures, conditional overlays
│           ├── store/                   # 29 granular split React contexts (incl. TabMetricsContext, BookmarksActionsContext)
│           ├── services/aetherClient.ts # Native WebView2 JSON-RPC bridge + standalone preview fallback
│           ├── i18n/                    # 5-locale (TR/EN/DE/FR/ES) 100%-parity localization
│           └── components/              # OnboardingModal, SyncSection, PasswordPopover (Hello unlock), Pages, Panels, Popovers
├── tests/                               # 42 Vitest test files (343 tests)
├── docs/                                # PRD, PRD-01..03, Architecture, Security & Performance documentation
└── package.json
```

---

## Prerequisites

- **OS:** Windows 10 / 11 (`x64`) with **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11).
- **Rust:** `rustup` / `cargo` with **`stable-x86_64-pc-windows-msvc`** and Visual Studio Build Tools + Windows 10/11 SDK (`rc.exe` is auto-discovered by `build.rs`; `windres` is supported as a GNU fallback).
- **Node.js & pnpm:** Node.js v22+ and `pnpm` v10+ (for building `out/renderer/`).

> **Windows PowerShell PATH Tip:** If `cargo` or `pnpm` is not on your default shell `PATH`, prepend them before running commands:
> ```powershell
> $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:APPDATA\npm;$env:PATH"
> ```

---

## Installation (Windows)

Each GitHub Release ships both an end-user installer and a portable single-file binary:

- **Windows Installer (Recommended):** `aether-browser-vX.Y.Z-windows-x64-setup.exe` — Standard Inno Setup wizard (per-user install without admin rights, Start Menu Search, Desktop shortcut, Installed Apps uninstaller, and Windows Default Web Browser registration).
- **Portable Binary:** `aether-browser-vX.Y.Z-windows-x64.exe` — Runs directly with zero installation; you can also install & register it on Windows at any time via **Settings → About → Windows Installation** or by passing `--install` / `--install-silent`.

---

## Build, Test & Verification Commands

```powershell
# 1. Install frontend dependencies & build the React Chrome UI bundle (out/renderer/: 66 files, 1.75 MB)
#    (Required before compiling aether-app, which embeds out/renderer/ via rust-embed)
pnpm install
pnpm build:renderer

# 2. Run frontend TypeScript check & Vitest suite (343 tests across 42 files)
pnpm typecheck
pnpm test

# 3. Run all Rust unit & integration tests (530 tests across 6 workspace crates) + strict Clippy
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# 4. Build & launch the native Windows release binary (19.71 MB)
cargo build --release
.\target\release\aether-browser.exe

# Optional: enforce mandatory Ed25519 release signature verification at compile time
cargo build --release --features aether-app/require-release-signing

# 5. Run the automated real-window Windows UI E2E gate (8/8 checks, isolated temp profile)
powershell -ExecutionPolicy Bypass -File scripts/ui-e2e-gate.ps1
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
| `Ctrl+F` | Find in Page (up to 5,000 matches across Shadow DOM & same-origin iframes) |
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

- [Product Requirements Document (PRD)](docs/PRD.md) — v2.9.2 verified implementation specification, measured benchmarks vs. v3.0 targets, complete feature matrix, and honest scope boundaries.
- [System Architecture](docs/ARCHITECTURE.md) — Native Rust + WebView2 multi-process model (`persist:chrome` + workspace containers), 6-crate Cargo workspace, JSON-RPC IPC contract, persistence schemas, and Mermaid state machines.
- [Security Architecture & Threat Model](docs/SECURITY.md) — v2.9.2 STRIDE threat model, WebView2 AppContainer & container isolation, 4-engine `adblock-rust` + built-in-only scriptlets, `aether-tunnel` isolation, TPM-CNG Windows Hello + Vault v2, NTFS user-only DACLs, Ed25519 updater verification, BYOS E2EE Sync, and `4` libFuzzer targets.
- [Performance Optimization Blueprint](docs/PERFORMANCE.md) — Measured `v2.9.2` E2E footprint, event-driven `Condvar` ticker, Windows EcoQoS + PID-filtered memory trimming, `TrySuspend()` + Hibernation governance, `DohConnPool` & 64 KiB relay buffers, `aether-chrome://localhost/favicon/<hash>` LRU cache, and `TabMetricsContext` decoupling.
