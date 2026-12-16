# Aether Browser — System Architecture

**Version:** 3.0.0 (Dual-Mode Native D2D Shell + Aura WebView2 · Waves 5–8 Verified)  
**Host Stack:** Rust (`stable-x86_64-pc-windows-msvc` · `tao` · `wry` · `webview2-com` · `windows` · `Direct2D` / `DirectWrite` / `D3D11` / `DirectComposition` · `adblock` · `aes-gcm` · `scrypt` · `zeroize` · `ed25519-dalek` · `arti-client` · `sysinfo` · `rust-embed`)  
**Chrome UI Stack:** Dual-Mode — **Mode A (`aura-webview`)**: React 19 · TypeScript · Pure Vite 6 · Tailwind CSS (`out/renderer/` embedded via `aether-chrome://localhost`, Hardware DWM Mica `html.aether-mica`) | **Mode B (`--native-shell` / `native-d2d`)**: Pure-Rust `aether-shell-native` Direct2D + DirectWrite + D3D11 + DirectComposition  
**Platform:** Windows 10 / 11 (x64)

---

## 1. Dual-Mode Multi-Process Native Rust Architecture

Aether Browser runs as a **21.03 MB (`22,049,792` bytes) native Rust executable (`target/release/aether-browser.exe`, `SHA-256: 5B06545A79E2891E2AE423A15D6C1FAFBB700A2E0CB2DAB71E208FD742A147CA`)** that operates in two verified shell modes:
- **Mode A (`aura-webview`, default):** Orchestrates the React 19 Chrome UI (`persist:chrome`) plus pooled OS WebView2 content tabs (`SharedTabEnvManager`), verified at **8/8 UI E2E Gate checks passing** (`1081.7 ms` cold boot, `7` processes, `56.3 MB` Host WS, `446.9 MB` Total WS, `396.6 MB` Total Private).
- **Mode B (`--native-shell` / `shellEngine: "native-d2d"`):** Renders the Chrome shell natively via Direct2D + DirectWrite + D3D11 + DirectComposition (`crates/aether-shell-native`), launching in **1 process** (`aether-browser.exe` only, zero Chrome/NTP WebView2 processes) at **457.6 ms** cold boot (**2.36x faster**) and **82.0 MB** Host / Total WS (**81.7% lower RAM**) / **85.83 MB** Total Private (**78.4% lower**).

All legacy Electron v1 code (`src/main/`, `src/preload/`, `electron`, `electron-vite`) has been purged.

```mermaid
flowchart TB
    subgraph OS["Windows 10 / 11 OS Process Space"]
        subgraph RustHost["Native Rust Host Process (aether-browser.exe — 21.03 MB · Mode A: 56.3 MB Host WS / Mode B: 82.0 MB Total WS)"]
            MAIN["crates/aether-app/src/main.rs & app_runtime.rs<br/>tao Event Loop, --native-shell / --profile=<id> Dispatch, Adaptive Condvar Ticker"]
            BROWSER["crates/aether-app/src/browser/<br/>SharedTabEnvManager (Direct QUIC + Lazy Tunneled), SidebarAppWebView (260..=640px),<br/>MV3 Extension Extractor/COM, Suspension/EcoQoS, Telemetry Worker, IPC Router"]
            HOOKS["crates/aether-app/src/webview2_hooks/<br/>Shield, Closed Shadow-DOM Autofill, CapturePreview Thumbnails, F12 DevTools Toggle,<br/>Certs, Permissions, 5,000-Match Find, CDP GC/Screenshot, Cutouts, Media, Reader"]
            LIMITER["crates/aether-app/src/limiter.rs, installer.rs, updater.rs, vault_hello.rs<br/>Win32 Job CPU Cap, EcoQoS, PID-Filtered EmptyWorkingSet, MOTW, Ed25519 Updater, TPM-CNG Hello"]
            CORE["crates/aether-core<br/>models/, storage/ (O(1) History), secrets.rs (DPAPI + NTFS DACLs), sync.rs (BYOS E2EE),<br/>Hibernation, Importer, Omnibox, Telemetry (DXGI VRAM + PDH GPU)"]
            SHIELD["crates/aether-shield<br/>4-Engine adblock-rust, evaluate_network_request_fast, Surrogates, Built-in Scriptlets, Off-Thread Recompile, Snapshot"]
            TUNNEL["crates/aether-tunnel<br/>start_lazy_off_with_preferred_port (0-thread), 64 KiB Relay, DohConnPool, DPI,<br/>Arti/Tor (.onion v3 + bridges + Ephemeral Private Tor), SSRF Defense"]
            VAULT["crates/aether-vault<br/>Vault v2: Passwords + VaultCard/VaultAddress (card:/address: AAD) + scrypt + HMAC-SHA256 + zeroize + TOTP"]
            SHELL["crates/aether-shell-native (Phase 3.x Native D2D Shell)<br/>Direct2D + DirectWrite + D3D11 + DirectComposition Chrome, Layout, HitTest, Theme, DWM Policy"]
            EMBED["crates/aether-app/src/assets.rs<br/>rust-embed out/renderer/ over aether-chrome://localhost + Strict CSP + 256-entry Favicon LRU + 24-entry/6 MB Thumb LRU"]
        end

        subgraph ChromeWV["Mode A Only: Chrome UI WebView2 (Isolated persist:chrome · aether-chrome://localhost)"]
            REACT["React 19 + Tailwind Aura Glass + Hardware DWM Mica (html.aether-mica)<br/>Granular Split Contexts (incl. TabMetricsContext) + Docked SidebarAppWebView + OverlayCutoutSync"]
            CLIENT["aetherClient.ts<br/>Native WebView2 JSON-RPC Bridge (window.ipc)"]
            REACT <--> CLIENT
        end

        subgraph Containers["SharedTabEnvManager Pooled WebView2 Environments (OS AppContainer Sandbox)"]
            C1["Shared Direct HTTP/3 QUIC Env (--enable-quic)<br/>ICoreWebView2Environment10 -> SetProfileName per Workspace"]
            C2["Lazy Tunneled Env (Live Migration + Lazy Spare Pre-Warming)<br/>Created Only When Tunnel Active / Requested"]
            C3["Private Tabs (SetIsInPrivateModeEnabled)<br/>& Background TrySuspend() + Windows EcoQoS"]
            C4["Hibernated Tabs<br/>DESTROYED — 0 MB Renderer RAM"]
            C5["Docked Right SidebarAppWebView (260..=640 px)<br/>Live Web Panel Integrated in Chrome Layout"]
        end
    end

    EMBED -->|"Mode A: aether-chrome://localhost/index.html + /favicon/<hash> + /thumb/<tab_id>"| ChromeWV
    CLIENT <-->|"JSON-RPC postMessage / __aetherResolve / __aetherEmit"| BROWSER
    MAIN --> BROWSER
    MAIN -->|"Mode B (--native-shell / native-d2d): 1 Process, 457.6 ms Boot, 82.0 MB WS"| SHELL
    BROWSER --> CORE
    BROWSER --> SHIELD
    BROWSER --> TUNNEL
    BROWSER --> VAULT
    BROWSER --> LIMITER
    BROWSER --> HOOKS
    BROWSER -.->|"Geometry / Hit-Test / DWM Tokens"| SHELL
    HOOKS -->|"add_WebResourceRequested (evaluate_network_request_fast / Surrogates)<br/>CapturePreview, Closed Shadow-DOM Autofill, SetWindowRgn Cutouts, CDP"| Containers
```

### Key Architectural Pillars
1. **Dual-Mode Shell (`aura-webview` vs. `native-d2d`) & `SharedTabEnvManager` Environment Pooling:**
   - **Mode A (`aura-webview`):** `WindowManagerState::chrome_web_context` mounts the React 19 Chrome UI (`Profiles/persist:chrome`, `aether-chrome://localhost/index.html`) with Hardware Windows 11 DWM Mica (`html.aether-mica`, zero `backdrop-filter: blur`) and stripped Edge bloat. Verified on Windows 11 at **1081.7 ms** cold boot, **7** processes, **56.3 MB** Host WS, **446.9 MB** Total WS (`396.6 MB` Private), and **8/8** UI E2E Gate PASS.
   - **Mode B (`--native-shell` / `shellEngine: "native-d2d"`):** `crates/aether-shell-native` renders the shell directly via **Direct2D + DirectWrite + D3D11 + DirectComposition**, verified on Windows 11 at **457.6 ms** cold boot (**2.36x faster**), **1** process (`aether-browser.exe` only; zero Chrome/NTP WebView2 processes), **82.0 MB** Host/Total WS (**81.7% lower RAM**), and **85.83 MB** Total Private (**78.4% lower**).
   - **Shared Tab Environments (`SharedTabEnvManager`):** Replaces one-env-per-workspace overhead with `ICoreWebView2Environment10::CreateCoreWebView2ControllerOptions` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`), using a **single shared Direct HTTP/3 QUIC environment (`--enable-quic`)** and a **lazy Tunneled environment** with live migration and lazy spare pre-warming.
2. **Event-Driven `Condvar` Ticker, EcoQoS, `CapturePreview` & Real DXGI/PDH GPU Telemetry:**
   - `app_runtime.rs` / `main.rs` replaces fixed high-frequency polling with an adaptive `Condvar` ticker (**120 ms** dirty / **2 s** active telemetry / **20 s** background-tab / **60 s** single-tab idle).
   - `ICoreWebView2_3::TrySuspend()` freezes idle background tabs (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 5 s`, sparing active/split/pinned/audible/loading/internal/`about:blank` tabs), paired with Windows **EcoQoS**, PID-filtered working-set trimming, CDP `HeapProfiler.collectGarbage`, Job Object CPU caps, and CDP Network throttling.
   - `CapturePreview` streams live PNG tab thumbnails via `aether-chrome://localhost/thumb/<tab_id>` (**24-entry / 6 MB LRU** in `assets.rs`), while `telemetry.rs` enriches Aether-PID-scoped `sysinfo` metrics with real Windows **DXGI (`IDXGIAdapter3::QueryVideoMemoryInfo`) VRAM**, **PDH GPU engine `%`**, and **GPU adapter name**.
3. **4-Engine Network + Scriptlet Shield with Single-Pass Fast Path:**
   - `aether-shield` isolates four `adblock-rust` engines behind a `RwLock`, exposes single-pass **`ShieldEngine::evaluate_network_request_fast`**, verifies warm binary snapshot metadata on startup, and runs filter list updates/recompilations off the UI thread.
   - `scriptlets.rs` strips `TRUSTED_SCRIPTLET_PERMISSION` from unsigned remote/custom filter lists (bundled built-in lists only), eliminates all page-visible `window.__aether*` JS globals (`WeakSet`/`WeakMap`/non-registered `Symbol()`), and enforces safe `WEBGL_debug_renderer_info` normalization.
4. **Lazy `aether-tunnel` with Arti/Tor `.onion` v3, Pluggable Transports & Ephemeral Private Tor:**
   - Starts lazily with zero background threads via `TunnelManager::start_lazy_off_with_preferred_port`.
   - Local HTTP/CONNECT proxy enforces `subtle::ConstantTimeEq` Basic `Proxy-Authorization` (`407` + per-peer failure rate limiting), `BasicAuthenticationRequested` gated on both `uri_matches_local_proxy` (`127.0.0.1:<port>`) and `auth_realm`, persistent TLS `DohConnPool` (max 4 idle streams/endpoint, 45 s TTL), 64 KiB relay buffers (`flush_per_chunk` only on Tor `DataStream`), and Fast Access DPI SNI splitting.
   - Embedded Arti/Tor (`arti-client` `onion-service-client` + `bridge-client`) supports **`.onion` v3 hidden services** (`is_onion_supported() == true`, strictly gated to `TunnelMode::Tor`), **pluggable transport bridge lines (`tor_bridges`)**, **Ephemeral Private Tor (`tor_ephemeral_private`)**, and first-party circuit isolation (`X-Aether-First-Party`). Whenever any proxy is active (`X-Aether-No-Lan: 1`), OS clearnet DNS resolution is skipped.
5. **Vault v2 (Passwords, Cards & Addresses), Closed Shadow-DOM Autofill, TPM-CNG Hello & BYOS E2EE Sync:**
   - `aether-vault` enforces `scrypt` (`log_n = 17`), per-entry AES-256-GCM + AAD (including `VaultCard` and `VaultAddress` with **`card:` / `address:` AAD domain separation**), whole-vault HMAC-SHA256, `zeroize`, and a DPAPI-pepper-bound `vault.lockout.json` MAC. Inline autofill uses a **closed Shadow-DOM pill** with zero `window.__aether*` globals.
   - `vault_hello.rs` wraps the Vault unlock secret via **TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP) with DPAPI fallback and CredUI `EqualSid` verification.
   - `aether-core::sync` delivers deterministic LWW + Tombstone CRDT sync across `.aethersync` bundles and SSRF-guarded BYOS HTTPS endpoints (no hosted cloud sync server exists).
6. **Multi-Profile Manifests, Docked Sidebar App & Zip-Slip-Safe MV3/Chrome Extensions:**
   - Multi-profile manifests + `--profile=<id>` switcher (`aether://profiles`), `StorageManager::try_new` exclusive `profile.lock` + protected NTFS user-only DACLs (`harden_path_user_only_acl`), real docked right **`SidebarAppWebView` (`260..=640` px)**, real **`F12` DevTools close toggle**, and a **pure-Rust zip-slip-safe MV3/Chrome extension extractor** (**64 MB / 2,048 file caps**, `CRX2`/`CRX3`/`ZIP`) + COM extension lifecycle (`aether://extensions`).

---

## 2. Cargo Workspace & Repository Structure

```text
aether-browser/
├── Cargo.toml                                # Rust Cargo workspace root (v3.0.0, 6 crates)
├── vite.config.ts                            # Pure Vite 6 config -> out/renderer/ (zero Electron deps)
├── vitest.config.ts                          # Vitest test runner config
├── tsconfig.json / tsconfig.web.json / tsconfig.test.json / tsconfig.node.json
├── package.json                              # Zero Electron deps (React 19, Vite 6, Tailwind, Vitest)
├── crates/
│   ├── aether-core/                          # Pure-Rust browser engine logic (103 tests: 94 unit + 5 adversarial + 4 wave5)
│   │   ├── Cargo.toml
│   │   ├── tests/adversarial_regression.rs   # Property & adversarial regression suite
│   │   ├── tests/wave5_models_telemetry.rs   # Wave 5 models & DXGI/PDH telemetry tests
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── models/                       # CamelCase Serde models (data, security, settings, tabs, telemetry)
│   │       ├── storage/                      # 250ms debounced writer, crash sentinel, O(1) indexed record_history()
│   │       ├── secrets.rs                    # DPAPI secret envelope + protected NTFS user-only DACLs
│   │       ├── sync.rs                       # Zero-knowledge BYOS E2EE Sync (v1 envelope + LWW/Tombstone CRDT)
│   │       ├── hibernation.rs                # Smart TrySuspend, Hibernation & RAM-limit selection
│   │       ├── importer.rs                   # Multi-profile (Default + Profile 1..N) Chromium/Firefox + CSV importer
│   │       ├── layout.rs                     # compute_split_bounds() single & dual pane geometry
│   │       ├── net.rs                        # Shared PUBLIC_SUFFIXES, IP/CIDR/SSRF & host normalization helpers
│   │       ├── omnibox.rs                    # Strict URL/localhost/custom-engine/bangs + safe calc
│   │       └── telemetry.rs                  # Aether-PID-scoped sysinfo CPU/RAM + DXGI VRAM & PDH GPU engine % telemetry
│   ├── aether-shield/                        # 4-engine adblock-rust Shield & Privacy engine (61 tests: 55 unit + 4 threat + 2 fast_path)
│   │   ├── Cargo.toml
│   │   ├── filters/                          # Bundled EasyList, EasyPrivacy, Malware, Annoyances, Cosmetic, TR
│   │   ├── tests/adversarial_threat.rs       # IDN/protocol/threat adversarial suite
│   │   ├── tests/fast_path.rs                # Single-pass evaluate_network_request_fast tests
│   │   └── src/
│   │       ├── lib.rs                        # 4-engine facade, fast-path evaluator, surrogates & off-thread recompilation
│   │       ├── cosmetic.rs                   # Domain cosmetic CSS rules
│   │       ├── scriptlets.rs                 # Built-in TRUSTED_SCRIPTLET_PERMISSION scriptlets, Anti-FP, zero window.__aether*
│   │       ├── snapshot.rs                   # Fast warm binary snapshot metadata check & serialization
│   │       ├── threat.rs                     # Safe Browsing, RFC 3492 IDN guard & view-source/file guards
│   │       └── updater.rs                    # SSRF-safe 5-hop HTTPS redirect, 15 MiB bounded ETag/304 updater (X-Aether-No-Lan: 1)
│   ├── aether-tunnel/                        # Local HTTP/CONNECT proxy, DoH, DPI & Arti/Tor (67 tests: 44 unit + 23 integration)
│   │   ├── Cargo.toml
│   │   ├── tests/integration_tests.rs
│   │   └── src/
│   │       ├── lib.rs                        # Lazy 0-thread start_lazy_off_with_preferred_port & HTTPS exit-IP probes
│   │       ├── proxy.rs                      # Local proxy, 64 KiB relay buffers, constant-time 407 auth & rate limiter
│   │       ├── doh.rs                        # Fail-closed DoH resolver + persistent HTTP/1.1 TLS DohConnPool
│   │       ├── dpi.rs                        # Fast Access DPI SNI splitting
│   │       ├── tor.rs                        # Embedded Arti/Tor (.onion v3 + bridges + Ephemeral Private Tor + X-Aether-First-Party)
│   │       ├── upstream.rs                   # Custom upstream proxy & fail-closed DoH dialer
│   │       └── security.rs                   # Short/octal/hex IPv4, Teredo, self-loop & cloud metadata defense
│   ├── aether-vault/                         # Pure-Rust Encrypted Password, Card & Address Vault v2 (32 tests: 27 unit + 4 envelope + 1 wave5)
│   │   ├── Cargo.toml
│   │   ├── tests/adversarial_envelope.rs
│   │   ├── tests/wave5_cards_addresses.rs
│   │   └── src/
│   │       ├── lib.rs                        # Vault API, VaultCard/VaultAddress (card:/address: AAD), DPAPI-pepper lockout MAC, v1->v2
│   │       ├── crypto.rs                     # AES-256-GCM + AAD + scrypt (log_n=17) + HMAC-SHA256 + zeroize
│   │       └── totp.rs                       # RFC 6238 TOTP 2FA generator
│   ├── aether-shell-native/                  # Phase 3.x Native Rust D2D + DirectWrite + D3D11 + DirectComposition Chrome Shell (11 tests: 6 unit + 5 integration)
│   │   ├── Cargo.toml
│   │   ├── tests/d2d_shell_integration.rs
│   │   └── src/
│   │       ├── lib.rs, layout.rs, hit_test.rs, compositor.rs, theme.rs, bench.rs
│   └── aether-app/                           # Native Windows executable (aether-browser.exe — 21.03 MB — 304 unit tests)
│       ├── Cargo.toml                        # Features: `require-release-signing`
│       ├── build.rs                          # WebView2Loader staging + MSVC rc.exe (windres fallback) icon embed
│       └── src/
│           ├── main.rs                       # Entry point, CLI dispatch (--native-shell, --profile=<id>) & adaptive Condvar ticker
│           ├── app_runtime.rs                # tao event loop orchestration & Condvar wakeup
│           ├── assets.rs                     # rust-embed aether-chrome://localhost + strict CSP + 256-entry favicon & 24-entry/6 MB thumb LRU
│           ├── browser/                      # SharedTabEnvManager, SidebarAppWebView, MV3 extension extractor/COM, multi-profile manifests, suspension/EcoQoS, telemetry & IPC
│           ├── compositor.rs                 # Native DWM Mica/corner/GDI brush compositor
│           ├── events.rs                     # Typed UserEvent channel for async callbacks -> main thread
│           ├── event_dispatch.rs             # Window & tray event dispatcher
│           ├── installer.rs                  # Native Windows per-user installer, shortcuts & registry registration
│           ├── instance_bootstrap.rs         # Single-instance named pipe (user-only DACL) & CLI handoff
│           ├── limiter.rs                    # Win32 Job CPU cap, EcoQoS, PID-filtered EmptyWorkingSet, MOTW, ShellExecuteW
│           ├── locale_strings.rs             # Native OS UI localized strings (GetUserDefaultUILanguage)
│           ├── translator.rs                 # In-place page & snippet translator + streaming AI client
│           ├── updater.rs                    # GitHub Releases checker, FILE_SHARE_READ TOCTOU-safe & ed25519-dalek::verify_strict updater
│           ├── vault_hello.rs                # Windows Hello v2 TPM-CNG (MS_PLATFORM_CRYPTO_PROVIDER) + DPAPI fallback + EqualSid
│           ├── user_event_dispatch.rs        # Typed UserEvent dispatcher
│           ├── user_event_ops.rs             # Async UserEvent operation handlers
│           ├── webview2_hooks/               # Modular WebView2 COM hooks (Shield, Closed Shadow-DOM Autofill, CapturePreview, F12 DevTools toggle, Cutouts, CDP)
│           ├── window_manager.rs             # Multi-window manager (Mode A aura-webview & Mode B native-d2d)
│           └── window_subclass.rs            # Win32 HWND subclassing
├── fuzz/                                     # 4 cargo-fuzz / libFuzzer targets + corpora
│   ├── Cargo.toml
│   ├── corpus/                               # Seed corpora for all 4 targets
│   └── fuzz_targets/                         # fuzz_net_ssrf.rs, fuzz_omnibox.rs, fuzz_shield_threat.rs, fuzz_vault_envelope.rs
├── scripts/
│   ├── ui-e2e-gate.ps1                       # Automated 8/8 real-window Windows UI E2E gate (out/ui-e2e-report.json)
│   └── sign-release-ed25519.mjs              # Ed25519 SHA256SUMS.txt release signing helper
├── src/
│   ├── shared/                               # Canonical domain, security, IPC & shortcut contracts (APP_VERSION 3.0.0)
│   └── renderer/
│       └── src/
│           ├── App.tsx                       # Shell, html.aether-mica, shortcuts, gestures, OverlayCutoutSync, docked sidebar & autofill banner
│           ├── index.css                     # Aura Glass + Hardware DWM Mica (zero backdrop-filter: blur, zero transition-all / transition-[width])
│           ├── store/                        # Granular split React contexts (incl. TabMetricsContext, BookmarksActionsContext)
│           ├── services/                     # aetherClient.ts, nativeTransport.ts, previewFallback.ts, boostUtils.ts
│           ├── hooks/                        # Custom React hooks
│           ├── utils/                        # Theme (applyMicaBackdrop), clipboard, downloads, navigation, workspace helpers
│           ├── i18n/                         # 5-locale (EN/TR/DE/FR/ES) 100%-parity localization
│           └── components/                   # ExtensionsPage, ProfileSwitcherPopover, Sidebar (260..=640px), VaultPage (Cards/Addresses), PerformancePage (DXGI/PDH), TunnelPopover (.onion/bridges), etc.
├── tests/                                    # 44 Vitest test files (357 tests)
└── docs/                                     # PRD, PRD-01..03, Architecture, Security & Performance documentation
```

---

## 3. Canonical JSON-RPC IPC Contract & React Store Architecture

### 3.1 Native Rust ↔ Chrome UI Transport (`aetherClient.ts` / `nativeTransport.ts` ↔ `crates/aether-app/src/browser/ipc_router.rs`)
1. **Request (Renderer → Rust):**
   `aetherClient.ts` delegates to `nativeTransport.ts`, which assigns a unique request ID (`rpc_<seq>`) with a 30 s timeout and sends:
   ```ts
   window.ipc.postMessage(JSON.stringify({ id, channel, args }));
   ```
2. **Dispatch (Rust `wry` `ipc_handler`):**
   - Strictly attached **only** to the privileged Chrome UI WebView (`aether-chrome://localhost/index.html` inside `persist:chrome`). Untrusted web tabs **never** have the `wry` JSON-RPC `ipc_handler` attached.
   - Dispatches `channel` to `aether-core`, `aether-shield`, `aether-tunnel`, `aether-vault`, `vault_hello.rs`, `limiter.rs`, `updater.rs`, `installer.rs`, or `webview2_hooks/`.
3. **Response (Rust → Renderer):**
   Rust resolves the promise on the Chrome UI WebView:
   ```ts
   window.__aetherResolve(id, ok, payload);
   ```
4. **Push Events (Rust → Renderer):**
   Live state updates push via `window.__aetherEmit(channel, payload)`, including `event:tabs-updated`, `event:metrics-updated`, `event:tab-metrics-updated` (decoupled per-tab CPU/RAM stream), `event:ai-stream-chunk`, `event:ai-stream-done`, and `event:sync-status-updated`.
5. **Standalone Preview Fallback:** Outside WebView2 (during `pnpm dev` or Vitest), `aetherClient.ts` lazily provides an in-memory `createPreviewFallbackAPI()` from `previewFallback.ts` (tree-shaken out of production `out/renderer/` bundles).

### 3.2 Canonical IPC Channel Domains (`src/shared/ipc.ts`)
| Namespace | Canonical `IPC_INVOKE` Channels |
| :--- | :--- |
| `app:*` / `chrome:*` / `window:*` / `updater:*` | `app:get-snapshot`, `chrome:ready`, `app:install-status`, `app:install-windows`, `app:open-default-apps`, `window:new`, `window:start-drag`, `window:minimize`, `window:maximize-toggle`, `window:close`, `window:fullscreen-toggle`, `window:set-insets`, `window:set-overlay-visible`, `window:set-overlay-cutouts`, `updater:get-state`, `updater:check`, `updater:download`, `updater:install-and-restart` |
| `tab:*` / `tabs:*` / `zoom:*` / `screenshot:*` / `translate:*` | `tab:create`, `tab:close`, `tabs:close-to-right`, `tabs:close-many`, `tab:activate`, `tab:reopen-closed`, `tabs:get-closed`, `tab:duplicate`, `tab:pin-toggle`, `tab:mute-toggle`, `tab:reorder`, `tab:detach-to-window`, `tab:drag-hover`, `tab:navigate`, `tab:go-back`, `tab:go-forward`, `tab:get-nav-history`, `tab:reload`, `tab:stop`, `tab:set-zoom`, `zoom:set`, `zoom:get`, `tabs:set-scroll-y`, `tab:hibernate`, `tab:wake`, `tab:hibernate-inactive`, `tab:find-in-page`, `tab:stop-find`, `tab:toggle-devtools`, `tab:capture-screenshot`, `screenshot:capture`, `tab:print`, `tab:save-pdf`, `tab:get-reader-content`, `tab:set-group`, `tab:move-to-workspace`, `tab:pip`, `tab:translate`, `tab:translate-in-place`, `tab:translate-restore`, `translate:text`, `tab:context-action`, `tab:apply-boost`, `tab:copy-clean-url`, `tab:view-source` |
| `group:*` / `workspace:*` / `split:*` / `omnibox:*` | `group:create`, `group:update`, `group:delete`, `workspace:create`, `workspace:switch`, `workspace:update`, `workspace:delete`, `split:enable`, `split:disable`, `split:set-ratio`, `split:swap`, `split:set-active-pane`, `omnibox:suggest` |
| `perf:*` | `perf:get-metrics`, `perf:set-eco-mode`, `perf:update-eco-policy`, `perf:update-limiter`, `perf:trim-memory`, `perf:kill-tab`, `perf:set-telemetry-active` |
| `security:*` / `shield:*` / `privacy:*` / `shortcuts:*` | `security:get-shield-config`, `security:update-shield-config`, `security:set-site-override`, `security:toggle-whitelist`, `security:toggle-forgetful-domain`, `security:get-shield-stats`, `security:reset-shield-stats`, `security:get-site-info`, `security:get-permissions`, `security:set-permission`, `security:respond-permission-prompt`, `security:clear-permissions`, `security:allow-cert-bypass`, `security:clear-site-data`, `privacy:clear-browsing-data`, `security:panic-burn`, `security:get-audit`, `shield:get-filter-lists`, `shield:update-filter-lists`, `shield:set-filter-list-enabled`, `shield:add-custom-filter-url`, `shield:remove-custom-filter-url`, `shortcuts:set-recording` |
| `tunnel:*` | `tunnel:get-status`, `tunnel:set-mode`, `tunnel:update-config`, `tunnel:new-tor-circuit`, `tunnel:test-connection` |
| `vault:*` / `clipboard:*` | `vault:get-status`, `vault:setup`, `vault:unlock`, `vault:lock`, `vault:set-auto-lock`, `vault:change-master-password`, `vault:list`, `vault:get`, `vault:save`, `vault:delete`, `vault:generate-password`, `vault:totp`, `vault:health`, `vault:check-breaches`, `vault:commit-prompt`, `vault:dismiss-prompt`, `vault:fill-tab`, `vault:autofill-state`, `vault:hello-status`, `vault:hello-enable`, `vault:hello-disable`, `vault:unlock-hello`, `clipboard:write-sensitive`, `clipboard:clear-if-matches` |
| `sync:*` | `sync:get-status`, `sync:setup-key`, `sync:configure`, `sync:export-bundle`, `sync:import-bundle`, `sync:run-now`, `sync:disconnect` |
| `bookmarks:*` / `history:*` / `downloads:*` / `shell:*` / `dialog:*` / `settings:*` | `bookmarks:list/add/remove/update/reorder/rename-folder/delete-folder/is-bookmarked/export-html/import-html`, `history:query/delete/delete-domain/delete-batch/clear`, `downloads:list/pause/resume/cancel/delete/open/show-in-folder/clear-completed`, `shell:show-file-in-folder`, `dialog:pick-folder`, `settings:get`, `settings:update` |
| `boosts:*` / `reading-list:*` / `notes:*` / `sessions:*` / `session:*` | `boosts:list/save/delete`, `reading-list:list/add/toggle-read/delete`, `notes:get`, `notes:save`, `sessions:list/save/restore/delete`, `session:restore-crash` |
| `importer:*` / `media:*` / `ai:*` | `importer:detect`, `importer:run`, `media:list`, `media:control`, `ai:chat`, `ai:chat-stream`, `ai:summarize-tab`, `ai:list-models`, `ai:cancel` |

### 3.3 Granular Split React Contexts & Chrome Rendering (`src/renderer/src/store/contexts.ts`)
To keep high-frequency telemetry, per-tab metrics, status-bar hover text, and omnibox/cutout updates isolated from chrome layout subtrees, renderer state is split across granular slice contexts (including `SettingsCoreContext`, `MetricsContext`, `TabMetricsContext`, `BookmarksContext`, `BookmarksActionsContext`, `VaultAutofillContext`, `TabsCoreContext`, `OverlayCoreContext`, `TunnelContext`, `ApiContext`, `I18nContext`, etc.; there is **no** monolithic `TelemetryContext`):

- Decoupling **`TabMetricsContext`** (`event:tab-metrics-updated`) from `TabsCoreContext` ensures background CPU/RAM updates never trigger full tab-strip or toolbar re-renders.
- **`aether-chrome://localhost/favicon/<hash>`** (256-entry LRU) and **`aether-chrome://localhost/thumb/<tab_id>`** (24-entry / 6 MB LRU backed by `CapturePreview`) eliminate base64 image JSON churn across tab snapshots.
- **Hardware DWM Mica & Zero Layout-Thrashing Animations (`index.css`):** `html.aether-mica` activates Windows 11 DWM Mica backdrop styling with zero `backdrop-filter: blur` and zero `transition-all` / `transition-[width]` animations.
- **Docked Right `SidebarAppWebView` (`Sidebar.tsx`):** Supports live docked web panels clamped to `260..=640` px with synchronized layout insets/cutouts.

---

## 4. Data Persistence Schemas

All persistent state is stored under `%APPDATA%\AetherBrowser\` by `crates/aether-core/src/storage/` using a **250 ms debounced background writer thread** (`aether-storage-writer`) with **atomic write-then-rename** (`*.tmp` → `std::fs::rename`), protected **NTFS user-only DACLs** (`harden_path_user_only_acl`) on the profile directory and sensitive files, and synchronous `flush()` on clean shutdown. All JSON keys use `#[serde(rename_all = "camelCase")]`.

| File | Owner Crate | Format / Encryption |
| :--- | :--- | :--- |
| `settings.json` | `aether-core` | Plaintext JSON (`BrowserSettings`, incl. `eco`, `shield`, `tunnel`, `resourceLimiter`, `ntpWidgets`, `sidebarApps`, `onboardingCompleted`; `aiApiKey` encrypted via Windows **DPAPI** in `secrets.rs`) |
| `workspaces.json` | `aether-core` | Plaintext JSON (`Workspace[]`: Personal, Work, Research, Private + user containers) |
| `groups.json` | `aether-core` | Plaintext JSON (`TabGroup[]`) |
| `session.json` | `aether-core` | Plaintext JSON (`SessionData` with `closedTabs`, excludes Private workspaces) |
| `session.active` | `aether-core` | Crash-recovery sentinel file created on startup and deleted on clean exit |
| `profile.lock` | `aether-core` | Exclusive OS file lock held by `StorageManager::try_new` while the profile is active |
| `session-snapshots.json` | `aether-core` | Plaintext JSON (`SessionSnapshot[]` user-saved sessions) |
| `bookmarks.json` | `aether-core` | Plaintext JSON (`Bookmark[]`, plus Netscape HTML import/export) |
| `history.json` | `aether-core` | Plaintext JSON (`HistoryEntry[]`, capped at 5,000, O(1) indexed `record_history()`, excludes Private) |
| `permissions.json` | `aether-core` | Plaintext JSON (`SitePermissionEntry[]` per-origin allow/deny/ask decisions) |
| `downloads.json` | `aether-core` | Plaintext JSON (`DownloadItem[]` with SHA-256 digests and danger metadata) |
| `boosts.json` | `aether-core` | Plaintext JSON (`Record<host, SiteBoostConfig>` with compiled CSS snapshot) |
| `reading-list.json` | `aether-core` | Plaintext JSON (`ReadingListItem[]`) |
| `notes.json` | `aether-core` | Plaintext JSON string (Quick Notes) |
| `vault.enc.json` | `aether-vault` | **AES-256-GCM Encrypted (v2)** — Base64 `kdf.salt`, `verifier.{iv,ciphertext}`, per-entry `encrypted.{iv,ciphertext}` with AAD (passwords, `VaultCard` with `card:` AAD, `VaultAddress` with `address:` AAD), and whole-vault HMAC-SHA256 `integrityMac` (NTFS user-only DACL) |
| `vault.hello.json` | `aether-app` | **Windows Hello v2** — `MS_PLATFORM_CRYPTO_PROVIDER` TPM-CNG RSA-2048 OAEP (`protection: "tpm-cng"`) or DPAPI fallback (`"dpapi-fallback"`), vault-salt-bound unlock payload |
| `vault.lockout.json` + local pepper | `aether-vault` | Persistent failed-attempt & lockout tracker protected by HMAC-SHA256 bound to a **DPAPI-sealed local pepper + vault header tag** |
| `sync` state (`AETHERSYNCSTATE1:`) | `aether-core` | DPAPI-sealed E2EE Sync passphrase/endpoint config & CRDT tombstones |
| `filter_lists/` & snapshot cache | `aether-shield` | Downloaded filter lists + fast binary snapshot cache with metadata verification |
| `Profiles/persist:chrome/` | `aether-app` | Isolated WebView2 user-data directory dedicated strictly to the privileged Chrome UI (`aether-chrome://localhost`) in Mode A (`aura-webview`) |
| `SharedTabEnvManager` dirs | `aether-app` | Shared Direct HTTP/3 QUIC env (`--enable-quic`) + lazy Tunneled env using `CreateCoreWebView2ControllerOptions` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`) |

---

## 5. Core State Machines

### 5.1 Two-Tier Tab Suspension, EcoQoS & Hibernation Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Active: Tab Created / Focused

    Active --> BackgroundLive: Another Tab Focused
    BackgroundLive --> Active: User Clicks Tab

    BackgroundLive --> Suspended: Idle >= trySuspendDelaySecs (30s / 10s / 5s)\n(Not Active, Split, Pinned, Audible, Loading, Internal, about:blank)\nICoreWebView2_3::TrySuspend() + Windows EcoQoS + HeapProfiler.collectGarbage
    Suspended --> Active: User Clicks Tab\nICoreWebView2_3::Resume() (<25ms) & Normal QoS

    Suspended --> Hibernated: Idle >= hibernateAfterMinutes OR RAM Hard Limit\n(Eligible Background Tab)
    BackgroundLive --> Hibernated: Manual Hibernate (Ctrl+Shift+E)

    note right of Hibernated
        Child WebView2 controller destroyed.
        0 MB renderer RAM, 0 OS PIDs.
        Metadata (~2 KB Rust struct) retained.
    end note

    Hibernated --> Restoring: User Clicks Tab
    Restoring --> Active: New Child WebView2 Created in Workspace Container

    Active --> Closed: Close Tab
    BackgroundLive --> Closed: Close Tab
    Suspended --> Closed: Close Tab
    Hibernated --> Closed: Close Tab
    Closed --> [*]
```

### 5.2 Split View Layout & Bounds State Machine

```mermaid
stateDiagram-v2
    [*] --> SinglePane

    SinglePane --> SplitActive: Enable Split View (Ctrl+\\)\nAssign leftTabId & rightTabId

    state SplitActive {
        [*] --> LeftFocused
        LeftFocused --> RightFocused: Focus Right WebView2
        RightFocused --> LeftFocused: Focus Left WebView2

        LeftFocused --> Resizing: Drag Divider
        RightFocused --> Resizing: Drag Divider
        Resizing --> LeftFocused: Clamp ratio [0.20..0.80] &\ncompute_split_bounds() -> set_bounds()
    }

    SplitActive --> SplitActive: Swap Panes (leftTabId <-> rightTabId)
    SplitActive --> SinglePane: Disable Split View OR Pane Closed
```

#### Deterministic Bounds & Win32 Cutout Region Clipping (`layout.rs`, `layout_chrome.rs`, `cutouts.rs`)
- **Viewport Insets (`window:set-insets`):** The Chrome UI reports content insets `{ top, bottom, left, right, cornerRadius, maxButtonRect }` via `window:set-insets`.
- **Win32 Cutout Region Clipping (`window:set-overlay-cutouts`):** Floating Chrome UI overlays (popovers, omnibox dropdown, context menus, status pill, toasts, Zen command island) remain live over 60 FPS video without hiding child WebViews. `OverlayCutoutSync` (`App.tsx`) tracks `[data-aether-cutout="true"]` rects via `ResizeObserver` / `MutationObserver` and sends them over `window:set-overlay-cutouts`; Rust (`webview2_hooks/cutouts.rs` & `browser/focus_cutouts.rs`) applies GDI `CreateRoundRectRgn` / `CombineRgn(RGN_DIFF)` / `SetWindowRgn` cutouts directly on visible child WebView2 HWNDs (skipping redundant updates via signature caching).
- **Full-Viewport Overlays (`window:set-overlay-visible`):** Full-viewport modal overlays (`ReaderOverlay`, `RegionCaptureOverlay`, and `OnboardingModal`) hide child WebView2 surfaces via `window:set-overlay-visible(true)`.
- **Cancellable AI Streaming (`ai:chat-stream` & `ai:cancel`):** `ipc_media_ai.rs` + `translator.rs` stream incremental tokens (`event:ai-stream-chunk`, `event:ai-stream-done`) with per-request `Arc<AtomicBool>` flags so `ai:cancel` aborts pending HTTP calls and chunked stream reads cleanly without leaking state.
- **Single Pane:** Active child `WebView2` receives `{ x, y, width, height }`.
- **Split View (`divider = 4px`):**
  - `left_w = floor((width - 4) * clamp(ratio, 0.20, 0.80))`
  - `right_w = width - 4 - left_w`
  - Left `WebView2`: `{ x, y, width: left_w, height }`
  - Right `WebView2`: `{ x: x + left_w + 4, y, width: right_w, height }`
