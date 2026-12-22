# Aether Browser (Single-Engine Aura Shell · Quiet Native Craft v3.1)

**A next-generation, low-overhead, security-hardened native Windows web browser** built with **Rust (`tao` + `http = "1"` + `webview2-com` + `aether-shell-native`)**, **Unified System WebView2 (`SharedTabEnvManager`)**, Brave's **`adblock-rust`**, **`aether-tunnel` (DoH / DPI bypass / Arti Tor with `.onion` v3 & bridges)**, **pure-Rust Vault v2 (Passwords, Cards & Addresses + TPM-CNG Windows Hello + BYOS E2EE Sync)**, and a **Quiet Native Craft v3.1 + DWM Mica** **React 19 + TypeScript + Pure Vite 6 + Tailwind** Chrome UI.

> **21.27 MB native release binary (`22,298,112` bytes, `tao` + `http = "1"` + `webview2-com`) · Idle NTP (UI E2E Gate 8/8 PASS): `618.3 ms` cold visible HWND (`5505180`), `7` processes, `55.54 MB` Host WS / `445.43 MB` Total WS (`S1-warm`: `391.04 MB` Total WS / `243.13 MB` Private), clean teardown (`leftovers=0`, `profileLockReleased=true`, `exitCode=0`) · Active `example.com`: `8` processes (`-38.5%`), `483.78 MB` Total WS (`-38.5%`) / `281.20 MB` Private (`-47.1%`) · Active `wikipedia.org`: `8` processes (`-38.5%`), `575.21 MB` Total WS (`-36.3%`) / `350.96 MB` Private (`-44.4%`) · 1,006 / 1,006 automated tests (628 Rust + 378 Vitest across 47 files, 0 React `act(...)` warnings) + 4 libFuzzer targets · 100% 5-locale parity (1,503 keys each) · 0 high/critical prod vulnerabilities.**

---

## Why Aether Replaced Electron & Dual-Env WebView2 with the Single-Engine Aura Shell

| Metric | Electron (v1, Purged) | Legacy Dual-Env WebView2 Baseline | Single-Engine Aura Shell (Verified) |
| :--- | :--- | :--- | :--- |
| **Host & Shell Runtime** | Node.js + V8 + Bundled Chromium | Separate Chrome + Tab WebView2 environments | Pure compiled Rust (`aether-browser.exe`, `tao` + `http = "1"` + `webview2-com`) + unified `SharedTabEnvManager` (`direct_env` hosting `chrome_webview` + web tabs) |
| **Frontend Bundler & UI** | `electron-vite` + `electron` (~300 MB dev bloat) | Pure Vite 6 (`out/renderer/`) | Pure Vite 6 (`out/renderer/` embedded via `rust-embed`, zero Vite warnings) · Quiet Native Craft v3.1 (`cobalt` default accent, `minimal` NTP backdrop, DWM Mica) |
| **Release Binary Size** | ~180–220 MB | Separate runtime bloat | **21.27 MB** (`22,298,112` bytes, `target/release/aether-browser.exe`) |
| **Cold Boot Latency (Win 11)** | Multi-second Electron/Chromium startup | Dual environment cold initialization | **618.3 ms** cold visible HWND (`5505180`, `<= 2500 ms` budget) |
| **Idle NTP Footprint** | ~180–300 MB host + private Chromium | `7` processes / `432.99 MB` Total WS (`A1-cold`) | **7 processes** (`<= 10`), **55.54 MB** Host WS (`<= 75 MB`), **445.43 MB** Total WS (`<= 475 MB`) · `S1-warm`: **391.04 MB** Total WS / **243.13 MB** Private · clean teardown (`leftovers=0`, `profileLockReleased=true`, `exitCode=0`) |
| **Active `example.com` Footprint** | Multi-process Chromium baseline | `13` processes, `786.58 MB` Total WS, `532.02 MB` Private (`A2-example`) | **8 processes** (**-38.5%**), **483.78 MB** Total WS (**-302.80 MB / -38.5%**), **281.20 MB** Private (**-250.82 MB / -47.1%**), `exitCode=0` |
| **Active `wikipedia.org` Footprint** | Multi-process Chromium baseline | `13` processes, `902.70 MB` Total WS, `631.53 MB` Private (`A3-wikipedia`) | **8 processes** (**-38.5%**), **575.21 MB** Total WS (**-327.49 MB / -36.3%**), **350.96 MB** Private (**-280.57 MB / -44.4%**), `exitCode=0` |
| **WebView2 & Tab Governance** | JS/Chromium throttling only | Split Chrome/Tab UDFs | `SharedTabEnvManager` (unified `direct_env` + lazy `tunneled_env`, `SetProfileName("aether-chrome")` for Chrome UI, non-destructive in-place `WebView2Profile` continuity, `BrowserProcessExited` flush wait) + `TrySuspend()` (`30 s` / `10 s` / `5 s`) + EcoQoS + Tier 2 Hibernation (**0 MB** renderer RAM) |
| **Ad & Tracker Blocking** | JS domain matcher | Shared `aether-shield` Rust engine | **4-Engine `adblock-rust`** + single-pass `evaluate_network_request_fast` + `$redirect` surrogates + built-in-only scriptlets |
| **Vault, Privacy & Extensions** | Node `crypto` | Pure-Rust Vault v2 | Pure-Rust Vault v2 (`scrypt log_n=17`, AES-256-GCM + AAD, Cards/Addresses, legacy backwards-compat, closed Shadow-DOM autofill) + TPM-CNG Hello + BYOS E2EE Sync + Tor `.onion` v3 & bridges + zip-slip-safe MV3/Chrome extension extractor |

> **Single-Engine Aura Shell Architecture:** Aether runs one unified `SharedTabEnvManager` (`direct_env`) hosting both the privileged `chrome_webview` (`SetProfileName("aether-chrome")`, `aether-chrome://` scheme registered ONLY on `direct_env`) and user web tabs, paired with pure-Rust Win32 `WM_NCHITTEST` / Snap Layouts & DWM Mica / Rounded Corners (`Win32DwmCompositor`, `DwmWindowPolicy` in `crates/aether-shell-native`) using `tao` + `http = "1"` + `webview2-com` directly (zero Direct2D/D3D11 chrome renderer). Passes **8/8** checks in the automated Windows 11 UI E2E Gate (`scripts/ui-e2e-gate.ps1`).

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
- **Unified Single-Engine WebView2 Environment (`SharedTabEnvManager`):** Hosts `chrome_webview` (`SetProfileName("aether-chrome")`, `aether-chrome://` scheme registered ONLY on `direct_env`) alongside web content tabs (`WebView2Profile` non-destructively reused in-place for v2.6.8 continuity or `Profiles/shared-tabs/direct`, unified Direct/Tunneled UDF with `BrowserProcessExited` flush wait). Uses `ICoreWebView2Environment10::CreateCoreWebView2ControllerOptions` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`) over a single shared Direct HTTP/3 QUIC environment (`--enable-quic`) plus a lazy Tunneled environment with live migration and lazy spare pre-warming.
- **Quiet Native Craft v3.1 + Hardware DWM Mica Chrome UI:**
  - Split React contexts (`src/renderer/src/store/contexts.ts` + modular `store/providers/*`, including `TabMetricsContext` wired cleanly via `IPC_EVENTS.TAB_METRICS_UPDATED` and `BookmarksActionsContext`, plus structural `Tab` reference sharing and single-IPC `app:get-snapshot` bootstrap hydration) decouple high-frequency telemetry from chrome trees, eliminating re-render storms and cold-start IPC waterfalls; `vite.config.ts` bundles `lucide-react` into a single `icons` chunk.
  - **Hardware Windows 11 DWM Mica Backdrop (`html.aether-mica`):** Uses native DWM Mica & rounded-corner composition (`Win32DwmCompositor`, `DwmWindowPolicy` in `crates/aether-shell-native`) with zero `backdrop-filter: blur`, zero `transition-all` / `transition-[width]` animations, `'cobalt'` default accent, and `'minimal'` calm NTP backdrop.
  - **`aether-chrome://localhost/favicon/<hash>` & `/thumb/<tab_id>` LRU Protocol Caches:** Bounded 256-entry favicon LRU cache plus `CapturePreview` live PNG tab thumbnails (`aether-chrome://localhost/thumb/<tab_id>`, **24-entry / 6 MB LRU**) in `assets.rs` eliminate base64 IPC churn.
  - **Eco Motion Discipline:** Visual micro-transitions remain active in `Balanced` and `Eco`; full motion-kill (`.eco-reduced-motion`) is reserved strictly for **`Ultra-Eco`** and `@media (prefers-reduced-motion: reduce)`.
  - **Win32 Cutouts & Native Occlusion:** `OverlayCutoutSync` + `SetWindowRgn` cutout clipping (`window:set-overlay-cutouts`) keeps floating overlays crisp over 60 FPS video; native Chromium **`CalculateNativeWinOcclusion`** is restored (not disabled), and `StrictOriginIsolation` is opt-in (`false` by default).
- **Real Windows DXGI + PDH GPU & Aether-Scoped Telemetry (`sysinfo`):** Background worker (`telemetry_worker.rs`) scopes `sysinfo` refreshes strictly to Aether's host PID and its own tracked WebView2 child PIDs (`GetProcessInfos`), enriched with real Windows **DXGI (`IDXGIAdapter3::QueryVideoMemoryInfo`) VRAM**, **PDH GPU engine `%`**, and **GPU adapter name** alongside Chromium `--type=gpu-process` CPU usage; memory/CPU savings counters are explicitly labeled as estimates (`Est. RAM Saved`).

### Real Security & Privacy by Default
- **4-Engine Network Shield (`crates/aether-shield`):** Isolated `ad_engine`, `tracker_engine`, `malware_engine`, and `annoyance_engine` (`adblock-rust`) with single-pass **`ShieldEngine::evaluate_network_request_fast`**, fast warm binary snapshot metadata verification, off-thread filter recompilation, third-party iframe (`subdocument`) blocking, built-in `$redirect` surrogates (`noopjs`, `1x1.gif`, `adsbygoogle`, `ima3.js`, `gpt.js`, etc.) with `204 No Content` fallback, and per-site Shield overrides.
- **Built-In-Only Scriptlets & Zero Page-Visible Globals (`scriptlets.rs`):** Remote and custom filter lists are stripped of **`TRUSTED_SCRIPTLET_PERMISSION`** (restricted exclusively to bundled built-in lists). All-frame cosmetic CSS, cookie banner dismissal, and anti-fingerprinting inject with **zero page-visible `window.__aether*` JS globals** (using `WeakSet`/`WeakMap` and non-registered `Symbol()`), normalized `WEBGL_debug_renderer_info` spoofing, deterministic Canvas/AudioContext jitter, and `Sec-GPC: 1`.
- **Safe Browsing, SmartScreen Default-On, Tracking Prevention & IDN Guard:** Blocks malware/phishing domains, RFC 3492 punycode/mixed-script/brand homographs, dangerous URI schemes (`javascript:`, `file:`, `vbscript:`, `ms-msdt:`, `search-ms:`, `data:text/html`), and non-user-initiated popups. The privileged `chrome_webview` (`SetProfileName("aether-chrome")` inside `direct_env`) disables SmartScreen reputation checks (`SetIsReputationCheckingRequired(false)`) and restricts `aether-chrome://` + JSON-RPC IPC strictly to `chrome_webview` (4-layer isolation across `env_manager.rs`, `navigation_gate.rs`, `resource_filter.rs`, and `NewWindowRequested`), while web tabs keep **SmartScreen default-on (opt-out)** (`smartscreenEnabled: true`) and map real WebView2 Tracking Prevention (`STRICT` / `BALANCED` / `NONE`).
- **Multi-Account Containers, Profile Manifests & MV3/Chrome Extensions:** Dedicated workspace profiles via `SharedTabEnvManager` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`), multi-profile manifests with `--profile=<id>` switching (`aether://profiles`), persistent per-site permissions, selective Clear Browsing Data, one-click **Panic Burn**, and a **pure-Rust zip-slip-safe MV3/Chrome extension extractor** (**64 MB / 2,048 file caps**, `CRX2`/`CRX3`/`ZIP`) + WebView2 COM extension lifecycle (`aether://extensions`).
- **Aether Tunnel (`crates/aether-tunnel`):** Lazy 0-thread `TunnelManager::start_lazy_off_with_preferred_port` startup, local HTTP/CONNECT proxy with `subtle::ConstantTimeEq` Basic `Proxy-Authorization` (`407` + failure rate limiting), **`BasicAuthenticationRequested` gated on BOTH `uri_matches_local_proxy` (`127.0.0.1:<port>`) AND `auth_realm`**, persistent HTTP/1.1 keep-alive TLS DoH pool (`DohConnPool`, max 4 idle streams/endpoint, 45 s TTL), 64 KiB proxy relay buffers (`flush_per_chunk` only on Tor `DataStream`), Fast Access DPI SNI splitting, embedded Arti/Tor (`arti-client` `onion-service-client` + `bridge-client`) supporting **`.onion` v3 hidden services** (`is_onion_supported() == true`, strictly gated to `TunnelMode::Tor`), **pluggable transport bridge lines (`tor_bridges`)**, **Ephemeral Private Tor (`tor_ephemeral_private`)**, first-party circuit isolation (`X-Aether-First-Party`), OS clearnet DNS skipped whenever any proxy is active (`X-Aether-No-Lan: 1`), and strict SSRF/Teredo/short-octal-hex IPv4/cloud-metadata defense.
- **Hardened Pure-Rust Vault v2 (Passwords, Cards & Addresses), TPM-CNG Windows Hello & NTFS DACLs (`crates/aether-vault`, `vault_hello.rs`):**
  - Vault v2 enforces a 10-char minimum master password, `scrypt` (`log_n = 17` prod / `12` test, 32-byte salt), per-entry AES-256-GCM + AAD (including encrypted **`VaultCard` & `VaultAddress`** with **`card:` / `address:` AAD domain separation**), whole-vault HMAC-SHA256, monotonic idle auto-lock, and `zeroize` on lock/drop, plus **closed Shadow-DOM inline autofill pill** (zero `window.__aether*` globals), **RFC 6238 TOTP**, **CSPRNG Password Generator**, **Password Health**, and **HIBP k-anonymity breach checks**.
  - **Windows Hello v2 (`vault.hello.json`):** Hardware-backed **TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP) with DPAPI fallback (`protection: "tpm-cng" | "dpapi-fallback"`), CredUI **`EqualSid`** caller verification, and 1-click unlock right inside **`PasswordPopover`**.
  - **Lockout & Disk Hardening:** `vault.lockout.json` MAC is bound to a **DPAPI-sealed local pepper + vault header tag**, and protected **NTFS user-only DACLs** (`harden_path_user_only_acl`) guard the profile directory and sensitive files alongside DPAPI-encrypted `aiApiKey` (`secrets.rs`).
- **Hardened Downloads & Ed25519-Verified Self-Updater (`updater.rs`, `downloads.rs`):** Download URLs are restricted to `https://`, `http://`, `blob:`, and `data:`, with sanitized filenames, streaming SHA-256 verification, NTFS Mark-of-the-Web (`Zone.Identifier`), and safe `ShellExecuteW` launch. Self-updates enforce `FILE_SHARE_READ` single-handle verification, `SHA256SUMS.txt` checks, **`ed25519-dalek::verify_strict`** detached signature verification (with compile-time `require-release-signing` / `AETHER_REQUIRE_RELEASE_SIGNING=1` enforcement option), and `security:get-audit` reporting live runtime booleans (`ed25519KeyConfigured`, `authenticodeSigned`, `helloHardwareBacked`, `smartscreenEnabled`, `strictTrackingPrevention`, `strictOriginIsolation`).
- **Deterministic Multi-Device BYOS E2EE Sync (`crates/aether-core/src/sync.rs`):** Zero-knowledge `SyncEnvelope` v1 (`scrypt` + HKDF-SHA256 + AES-256-GCM + HMAC-SHA256) with LWW + Tombstone CRDT sync across `.aethersync` bundles and SSRF-guarded BYOS HTTPS servers for **Bookmarks**, **Settings** (excluding local DPAPI secrets), **Workspaces** (excluding Private), **Reading List**, **History**, **Open Tabs**, and the **already-encrypted `vault.enc.json` ciphertext envelope**.
- **Transparency Note on Network Requests:** Aether collects **zero analytics or telemetry**. Background requests are limited to optional filter list updates (`15 MiB` cap, ETag/304) and optional GitHub Releases update checks (`autoCheckUpdates`), plus explicit user-triggered BYOS Sync, HIBP k-anonymity checks, AI requests, or Translation (with an explicit external-translation privacy notice before sending page text).

### Productivity, Onboarding & UX
- **3-Step Onboarding Wizard & OS Locale Detection:** `OnboardingModal.tsx` guides first-run setup (Language & Welcome, Theme & Chrome Shell, Browser Import), initialized via Windows **`GetUserDefaultUILanguage`** across **5 locales (`EN`, `TR`, `DE`, `FR`, `ES`) at 100% key parity (`1,503` keys each)**.
- **Streaming Privacy-First AI Assistant (`ai:chat-stream` & `ai:cancel`):** Real-time token streaming from Local Ollama (100% private) or BYOK (OpenAI / Anthropic / Custom) with one-click **Summarize Current Page** and instant cancellation.
- **Multi-Profile Browser Data Importer (`crates/aether-core/src/importer.rs`):** Detects `Default` + `Profile 1..N` across Chrome, Edge, Brave, Opera, Opera GX, Vivaldi, and Firefox (bookmarks, history, and **CSV import** for browser passwords).
- **Cross-Frame & Shadow-DOM Find-in-Page:** CSS Custom Highlight API search supporting up to **5,000 matches** across open `shadowRoot` and same-origin `iframe` documents.
- **Modern Tab & Productivity Suite:** Horizontal & Vertical Tabs (`Alt+Shift+V`), **Tab Groups**, **Auto Tab Islands**, **Pinned Tabs**, resizable **Split View (`Ctrl+\`)**, **Visual Tab Switcher (`Ctrl+Shift+Y`)** & **Tab Hover Card** with live `CapturePreview` PNG thumbnails (`aether-chrome://localhost/thumb/<tab_id>`), **real docked right `SidebarAppWebView` (`260..=640` px)**, **Multi-Profile switcher (`--profile=<id>` & `aether://profiles`)**, **Global Media & PiP Hub**, **Page Snapshot (Visible / Region / Full-Page CDP)**, **Reader View + TTS Read Aloud**, **Mouse Gestures**, **Site Boosts**, **Focus Timer**, **Quick Notes**, **Reading List**, **Saved Sessions & Crash Recovery**, **real `F12` DevTools close toggle**, and **Spatial Studio / Unified Island / Classic / Zen Mode** shells.

---

## Honest Scope & Known Limitations (Verified)

- **Platform:** Windows 10 / 11 (`x64`, `stable-x86_64-pc-windows-msvc`) only.
- **Code Signing:** Commercial Windows Authenticode code-signing certificate (`WINDOWS_SIGN_PFX`) is an external release-signing credential; Ed25519 manifest signing (`SHA256SUMS.txt.sig`) and PE signature check hooks exist, while unsigned builds report `authenticodeSigned: false` in `security:get-audit`.
- **No Hosted Cloud Sync:** A hosted centralized cloud sync server does not exist; sync intentionally uses user-controlled Bring-Your-Own-Server (BYOS) HTTPS endpoints and local E2EE `.aethersync` bundles.
- **MV3 / Chrome Extensions Scope:** Pure-Rust zip-slip-safe extractor (`64 MB` / `2,048` file caps, `CRX2`/`CRX3`/`ZIP`) + WebView2 COM extension lifecycle (`aether://extensions`) run within Microsoft Edge WebView2's supported extension model rather than full Chrome Web Store API parity.
- **Tor Mode Scope:** Embedded Arti/Tor (`arti-client` `onion-service-client` + `bridge-client`) supports IP Tunneling with first-party circuit isolation (`X-Aether-First-Party`), **`.onion` v3 hidden services** (`is_onion_supported() == true`, strictly gated to `TunnelMode::Tor`), **pluggable transport bridge lines (`tor_bridges`)**, and **Ephemeral Private Tor (`tor_ephemeral_private`)**.
- **Single-Engine Shell Status:** The unified Aura WebView2 shell passes **8/8** checks in `scripts/ui-e2e-gate.ps1` (`618.3 ms` cold visible HWND, `7` processes, `55.54 MB` Host WS / `445.43 MB` Total WS, clean teardown with `leftovers=0`, `profileLockReleased=true`, `exitCode=0`), with pure-Rust Win32 `WM_NCHITTEST` / Snap Layouts & DWM Mica / Rounded Corners via `crates/aether-shell-native` (zero Direct2D/D3D11 chrome renderer).

---

## Cargo Workspace & Project Structure

```text
aether-browser/
├── Cargo.toml                           # Rust Cargo workspace root (v4.4.1, 14 active crates + gpui standalone)
├── vite.config.ts                       # Pure Vite 6 build -> out/renderer/ (zero Electron deps)
├── crates/
│   ├── aether-core/                     # Pure-Rust browser engine logic (107 tests)
│   │   ├── tests/adversarial_regression.rs
│   │   ├── tests/wave5_models_telemetry.rs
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
│   │       └── telemetry.rs             # Aether-PID-scoped sysinfo + Windows DXGI VRAM & PDH GPU telemetry
│   ├── aether-shield/                   # 4-engine adblock-rust Shield & Privacy engine (64 tests)
│   │   ├── filters/                     # Bundled EasyList, EasyPrivacy, Malware, Annoyances, Cosmetic, TR
│   │   ├── tests/adversarial_threat.rs
│   │   ├── tests/fast_path.rs
│   │   └── src/
│   │       ├── lib.rs                   # 4-engine facade, single-pass evaluate_network_request_fast, surrogates & off-thread recompile
│   │       ├── cosmetic.rs              # Domain cosmetic CSS rules
│   │       ├── scriptlets.rs            # Built-in TRUSTED_SCRIPTLET_PERMISSION scriptlets, zero window.__aether*, Anti-FP
│   │       ├── snapshot.rs              # Fast binary snapshot cache with metadata verification
│   │       ├── threat.rs                # Safe Browsing, RFC 3492 IDN guard & view-source/file guards
│   │       └── updater.rs               # SSRF-safe 5-hop HTTPS redirect, 15 MiB ETag/304 updater (X-Aether-No-Lan: 1)
│   ├── aether-tunnel/                   # Local HTTP/CONNECT proxy, DoH, DPI & Arti/Tor (.onion v3 + bridges) (67 tests)
│   │   ├── tests/integration_tests.rs
│   │   └── src/
│   │       ├── lib.rs                   # Lazy 0-thread start_lazy_off_with_preferred_port & HTTPS exit-IP probes
│   │       ├── proxy.rs                 # Local HTTP/CONNECT server, 64 KiB relay buffers, constant-time 407 auth + rate limit
│   │       ├── doh.rs                   # Fail-closed DoH resolver + persistent HTTP/1.1 TLS DohConnPool
│   │       ├── dpi.rs                   # Fast Access DPI SNI splitting
│   │       ├── tor.rs                   # Embedded Arti/Tor (.onion v3 + bridges + Ephemeral Private Tor + X-Aether-First-Party)
│   │       ├── upstream.rs              # Custom upstream proxy & fail-closed DoH dialer
│   │       └── security.rs              # Short/octal/hex IPv4, Teredo, self-loop & cloud metadata defense
│   ├── aether-vault/                    # Hardened pure-Rust Password, Card & Address Vault v2 (38 tests)
│   │   ├── tests/adversarial_envelope.rs
│   │   ├── tests/legacy_backwards_compat.rs
│   │   ├── tests/wave5_cards_addresses.rs
│   │   └── src/
│   │       ├── lib.rs                   # Vault API, VaultCard/VaultAddress (card:/address: AAD), DPAPI-pepper lockout MAC, legacy->v2
│   │       ├── crypto.rs                # AES-256-GCM + AAD + scrypt (log_n=17) + HMAC-SHA256 + zeroize
│   │       └── totp.rs                  # RFC 6238 TOTP 2FA generator
│   ├── aether-shell-native/             # Pure-Rust Win32 WM_NCHITTEST / Snap Layouts & DWM Mica / Rounded Corners (16 tests; zero D2D/D3D11)
│   │   ├── tests/dwm_compositor_integration.rs
│   │   └── src/
│   │       ├── lib.rs, hit_test.rs, compositor.rs, theme.rs
│   └── aether-app/                      # Native Windows host binary (aether-browser.exe — 21.27 MB, 336 tests)
│       ├── Cargo.toml                   # Features: `require-release-signing`
│       ├── build.rs                     # WebView2Loader staging + MSVC rc.exe (windres fallback) icon embed
│       └── src/
│           ├── main.rs                  # Entry point, CLI dispatch (--profile=<id>) & adaptive Condvar ticker
│           ├── app_runtime.rs           # tao event loop orchestration & Condvar wakeup
│           ├── assets.rs                # rust-embed aether-chrome://localhost + strict CSP + 256-entry favicon & 24-entry/6 MB thumb LRU
│           ├── browser/                 # SharedTabEnvManager, SidebarAppWebView, Extensions extractor/COM, Containers, Tab/Split, EcoQoS, Telemetry & IPC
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
│           ├── webview2_hooks/          # Modular WebView2 COM hooks (SharedTabEnvManager, Shield, Closed Shadow-DOM Autofill, CapturePreview, F12 DevTools toggle, Cutouts)
│           ├── window_manager.rs        # Multi-window manager (unified chrome_webview + BrowserEngine)
│           └── window_subclass.rs       # Win32 HWND subclassing & Snap Layouts
├── fuzz/                                # 4 cargo-fuzz / libFuzzer targets + corpora (net_ssrf, omnibox, shield_threat, vault_envelope)
├── scripts/                             # ui-e2e-gate.ps1 (8/8 Windows UI E2E checks) & sign-release-ed25519.mjs
├── src/
│   ├── shared/                          # Canonical TS types, IPC contracts & constants (APP_VERSION 4.4.1)
│   └── renderer/                        # React 19 + Pure Vite 6 + Tailwind Aura Glass + DWM Mica Chrome UI
│       └── src/
│           ├── App.tsx                  # Lean shell root, inset sync, html.aether-mica & private mode coordination
│           ├── shell/                   # Modular shell controllers (shortcuts, cutouts, split stage, F11 fullscreen, overlays)
│           ├── store/                   # Granular split React contexts & modular domain providers + single-IPC bootstrap
│           ├── services/aetherClient.ts # Native WebView2 JSON-RPC bridge + standalone preview fallback
│           ├── i18n/                    # 5-locale (EN/TR/DE/FR/ES) 100%-parity localization (1,503 keys each)
│           └── components/              # ExtensionsPage, ProfileSwitcherPopover, SidebarAppWebView, VaultPage (Cards/Addresses), OnboardingModal, etc.
├── tests/                               # 47 Vitest test files (378 tests, 0 act warnings)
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
# 1. Install frontend dependencies & build the React Chrome UI bundle (out/renderer/)
#    (Required before compiling aether-app, which embeds out/renderer/ via rust-embed)
pnpm install
pnpm build

# 2. Run frontend TypeScript check, Vitest suite (47 files / 378 tests) & production dependency audit
pnpm typecheck
pnpm test
pnpm audit --prod --audit-level=high

# 3. Check formatting, strict Clippy & all Rust unit/integration tests (628 tests across 6 crates)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast

# 4. Build & launch the native Windows release binary (21.27 MB)
cargo build --release
.\target\release\aether-browser.exe

# Optional: enforce mandatory Ed25519 release signature verification at compile time
cargo build --release --features aether-app/require-release-signing

# 5. Run the automated real-window Windows UI E2E gate (8/8 checks, out/ui-e2e-report.json)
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

- [Product Requirements Document (PRD)](docs/PRD.md) — Verified product specification (`v3.1.0` / Quiet Native Craft), complete feature matrix, and honest scope boundaries.
- [System Architecture](docs/ARCHITECTURE.md) — Single-Engine Aura Shell architecture (`SharedTabEnvManager` hosting `chrome_webview` + web tabs in `direct_env`, `aether-shell-native` Win32 `WM_NCHITTEST` & DWM Mica), 6-crate Cargo workspace (`628` Rust tests), JSON-RPC IPC contract, persistence schemas, and Mermaid state machines.
- [Security Architecture & Threat Model](docs/SECURITY.md) — STRIDE threat model, `SharedTabEnvManager` 4-layer isolation, 4-engine `adblock-rust` + built-in-only scriptlets, `aether-tunnel` (`.onion` v3 + bridges + Ephemeral Private Tor), Vault v2 (Passwords, Cards & Addresses + closed Shadow-DOM autofill) + TPM-CNG Hello, zip-slip-safe MV3/Chrome extension extractor, Ed25519 updater verification, BYOS E2EE Sync, and `4` libFuzzer targets.
- [Performance Optimization Blueprint](docs/PERFORMANCE.md) — Live Windows 11 Single-Engine benchmarks (Idle NTP, `example.com`, `wikipedia.org` vs. legacy dual-env baseline), `SharedTabEnvManager` (unified `direct_env` HTTP/3 QUIC + lazy `tunneled_env`), single-pass `evaluate_network_request_fast`, lazy 0-thread `TunnelManager`, real DXGI VRAM + PDH GPU telemetry, `CapturePreview` thumbnail LRU (`24-entry / 6 MB`), and event-driven `Condvar` + EcoQoS governance.
