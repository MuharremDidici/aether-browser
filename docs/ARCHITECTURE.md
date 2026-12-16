# Aether Browser v2 — System Architecture

**Version:** 2.9.2 (Native Rust + System WebView2 + 4-Engine `adblock-rust` + Aether Tunnel + Vault v2 / TPM-CNG Hello + BYOS E2EE Sync)  
**Host Stack:** Rust (`stable-x86_64-pc-windows-msvc` · `tao` · `wry` · `webview2-com` · `windows` · `adblock` · `aes-gcm` · `scrypt` · `zeroize` · `ed25519-dalek` · `arti-client` · `sysinfo` · `rust-embed`)  
**Chrome UI Stack:** React 19 · TypeScript · Pure Vite 6 · Tailwind CSS (`out/renderer/`: 66 files, 1.75 MB embedded into `aether-browser.exe` via `aether-chrome://localhost`)  
**Platform:** Windows 10 / 11 (x64)

---

## 1. Multi-Process Native Rust + WebView2 Architecture

Aether Browser v2 runs as a **19.71 MB native Rust executable (`target/release/aether-browser.exe`)** orchestrating OS-native **Microsoft Edge WebView2** instances via `tao`, `wry`, and `webview2-com`. All legacy Electron v1 code (`src/main/`, `src/preload/`, `electron`, `electron-vite`) has been purged.

```mermaid
flowchart TB
    subgraph OS["Windows 10 / 11 OS Process Space"]
        subgraph RustHost["Native Rust Host Process (aether-browser.exe — 19.71 MB · 54.89 MB Idle Host WS)"]
            MAIN["crates/aether-app/src/main.rs & app_runtime.rs<br/>tao Event Loop, Adaptive Condvar Ticker, Compositor & Window Manager"]
            BROWSER["crates/aether-app/src/browser/<br/>Container WebContexts, Tabs, Split View, Suspension/EcoQoS, Telemetry Worker, IPC Router"]
            HOOKS["crates/aether-app/src/webview2_hooks/<br/>Shield, Certs, Permissions, 5,000-Match Find, CDP GC/Screenshot, Cutouts, Media, Reader"]
            LIMITER["crates/aether-app/src/limiter.rs, installer.rs, updater.rs, vault_hello.rs<br/>Win32 Job CPU Cap, EcoQoS, PID-Filtered EmptyWorkingSet, MOTW, Ed25519 Updater, TPM-CNG Hello"]
            CORE["crates/aether-core<br/>models/, storage/ (O(1) History), secrets.rs (DPAPI + NTFS DACLs), sync.rs (BYOS E2EE), Hibernation, Importer, Omnibox, Telemetry"]
            SHIELD["crates/aether-shield<br/>4-Engine adblock-rust, Surrogates, Built-in Scriptlets, Off-Thread Recompile, Snapshot Cache"]
            TUNNEL["crates/aether-tunnel<br/>Local HTTP/CONNECT Proxy (64 KiB Relay), DohConnPool, DPI, Arti/Tor IP Tunnel, SSRF Defense"]
            VAULT["crates/aether-vault<br/>Vault v2: AES-256-GCM + AAD + scrypt (log_n=17) + HMAC-SHA256 + DPAPI Pepper Lockout + zeroize + TOTP"]
            SHELL["crates/aether-shell-native (Phase 3.0 Foundation)<br/>Pure-Rust Geometry, Hit-Testing, DWM Policy & Bench Harness"]
            EMBED["crates/aether-app/src/assets.rs<br/>rust-embed serves out/renderer/ over aether-chrome://localhost + 256-entry Favicon LRU"]
        end

        subgraph ChromeWV["Chrome UI WebView2 (Isolated persist:chrome · aether-chrome://localhost)"]
            REACT["React 19 + Tailwind Aura Glass + Eco UI<br/>29 Granular Split Contexts (incl. TabMetricsContext) + Win32 OverlayCutoutSync"]
            CLIENT["aetherClient.ts<br/>Native WebView2 JSON-RPC Bridge (window.ipc)"]
            REACT <--> CLIENT
        end

        subgraph Containers["Isolated Per-Workspace WebView2 Containers (OS AppContainer Sandbox)"]
            C1["Personal (persist:personal)<br/>Active & Split Tabs (SmartScreen On by Default)"]
            C2["Work / Research (persist:work, persist:research)<br/>Dedicated WebContext Data Dirs (Profiles/)"]
            C3["Background Suspended Tabs<br/>ICoreWebView2_3::TrySuspend() + Windows EcoQoS"]
            C4["Private Container (private:ephemeral)<br/>Temp Data Dir + Orphan Sweep on Startup/Exit"]
            C5["Hibernated Tabs<br/>DESTROYED — 0 MB Renderer RAM"]
        end
    end

    EMBED -->|"aether-chrome://localhost/index.html + Strict CSP + /favicon/<hash>"| ChromeWV
    CLIENT <-->|"JSON-RPC postMessage / __aetherResolve / __aetherEmit"| BROWSER
    MAIN --> BROWSER
    BROWSER --> CORE
    BROWSER --> SHIELD
    BROWSER --> TUNNEL
    BROWSER --> VAULT
    BROWSER --> LIMITER
    BROWSER --> HOOKS
    BROWSER -.->|"Geometry / Hit-Test Tokens"| SHELL
    HOOKS -->|"add_WebResourceRequested (Surrogates / 204)<br/>NavigationStarting, PermissionRequested, SetWindowRgn Cutouts, CDP"| Containers
```

### Key Architectural Pillars
1. **Isolated Dual WebView2 Environments (`persist:chrome` vs. Workspace Containers):**
   - `WindowManagerState::chrome_web_context` mounts the React 19 Chrome UI in its own dedicated UserDataFolder (`Profiles/persist:chrome`), shared across all browser windows and served exclusively from `aether-chrome://localhost/index.html` (`assets.rs`). Offline Chrome UI launches with stripped Edge SmartScreen/WebOOUI/Privacy Sandbox bloat.
   - Untrusted web tabs run inside separate per-workspace `WebContext` containers (`Profiles/persist:personal`, `persist:work`, `persist:research`, or ephemeral `private:ephemeral` temp dirs) with OS AppContainer isolation and SmartScreen default-on (`smartscreenEnabled: true`).
   - Because two WebView2 environments (`persist:chrome` + `persist:personal`) stay resident today, idle `aether://newtab` footprint is **433.74 MB Total WS across 7 processes** (**54.89 MB Host WS**). PRD-03 Phases 3.1–3.4 will replace the Chrome UI WebView2 using `crates/aether-shell-native` (currently Phase 3.0 foundation only).
2. **Event-Driven `Condvar` Ticker, OS-Level Suspension & Windows EcoQoS:**
   - `app_runtime.rs` / `main.rs` replaces fixed high-frequency polling with an adaptive `Condvar` ticker (**120 ms** dirty / **2 s** active telemetry / **20 s** background-tab / **60 s** single-tab idle).
   - `ICoreWebView2_3::TrySuspend()` freezes idle background tabs after policy delay (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 5 s`, sparing active/split/pinned/audible/loading/internal/`about:blank` tabs), paired with real Windows **EcoQoS** (`SetProcessInformation` `ProcessPowerThrottling` ExecutionSpeed + `BELOW_NORMAL_PRIORITY_CLASS`), safe PID-filtered working-set trimming, CDP `HeapProfiler.collectGarbage`, Job Object CPU caps, and CDP Network throttling.
3. **4-Engine Network + Scriptlet Shield with Fast Snapshot Verification & Off-Thread Recompilation:**
   - `aether-shield` isolates four `adblock-rust` engines behind a `RwLock`, verifies warm binary snapshot metadata on startup, and runs filter list updates/recompilations off the UI thread.
   - `scriptlets.rs` strips `TRUSTED_SCRIPTLET_PERMISSION` from unsigned remote/custom filter lists (bundled built-in lists only), eliminates all page-visible `window.__aether*` JS globals (`WeakSet`/`WeakMap`/non-registered `Symbol()`), and enforces safe `WEBGL_debug_renderer_info` normalization.
4. **Isolated Aether Tunnel (`crates/aether-tunnel`):**
   - Local HTTP/CONNECT proxy with constant-time (`subtle::ConstantTimeEq`) Basic `Proxy-Authorization` (`407` + per-peer failure rate limiting), `BasicAuthenticationRequested` gated on both `uri_matches_local_proxy` (`127.0.0.1:<port>`) and `auth_realm`, persistent HTTP/1.1 keep-alive TLS DoH connection pool (`DohConnPool`, max 4 idle streams/endpoint, 45 s TTL), 64 KiB relay buffers (`flush_per_chunk` only on Tor `DataStream`), Fast Access DPI SNI splitting, and embedded Arti/Tor **IP Tunnel** with first-party circuit isolation (`X-Aether-First-Party`, without `.onion` hidden services or pluggable transports).
   - Whenever any proxy is active (`X-Aether-No-Lan: 1`), OS clearnet DNS resolution is skipped (`translator.rs`, `updater.rs`, `sync.rs`).
5. **Hardened Vault v2, TPM-CNG Windows Hello & Deterministic BYOS E2EE Sync:**
   - `vault_hello.rs` wraps the Vault unlock secret via **TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP) with DPAPI fallback (`protection: "tpm-cng" | "dpapi-fallback"`) and CredUI `EqualSid` verification.
   - `aether-vault` enforces `scrypt` (`log_n = 17`), per-entry AES-256-GCM + AAD, whole-vault HMAC-SHA256, `zeroize`, and a `vault.lockout.json` MAC bound to a DPAPI-sealed local pepper + vault header tag.
   - `aether-core::sync` delivers deterministic LWW + Tombstone CRDT sync across local `.aethersync` bundles and SSRF-guarded BYOS HTTPS endpoints for Bookmarks, Settings, Workspaces, Reading List, History, Open Tabs, and encrypted `vault.enc.json` ciphertext envelopes.
6. **Multi-Window & Profile Safety:** `StorageManager::try_new` acquires an exclusive OS `profile.lock` and applies protected **NTFS user-only DACLs** (`harden_path_user_only_acl`) on the profile directory and sensitive files; `mounted_partitions` refcounting + `pending_partition_wipes` coordinate multi-window partition safety.

---

## 2. Cargo Workspace & Repository Structure

```text
aether-browser/
├── Cargo.toml                                # Rust Cargo workspace root (v2.9.2, 6 crates)
├── vite.config.ts                            # Pure Vite 6 config -> out/renderer/ (66 files, 1.75 MB)
├── vitest.config.ts                          # Vitest test runner config
├── tsconfig.json / tsconfig.web.json / tsconfig.test.json / tsconfig.node.json
├── package.json                              # Zero Electron deps (React 19, Vite 6, Tailwind, Vitest)
├── crates/
│   ├── aether-core/                          # Pure-Rust browser engine logic (97 tests)
│   │   ├── Cargo.toml
│   │   ├── tests/adversarial_regression.rs   # Property & adversarial regression suite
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
│   │       └── telemetry.rs                  # Aether-PID-scoped sysinfo CPU/RAM & GPU-process CPU telemetry
│   ├── aether-shield/                        # 4-engine adblock-rust Shield & Privacy engine (59 tests)
│   │   ├── Cargo.toml
│   │   ├── filters/                          # Bundled EasyList, EasyPrivacy, Malware, Annoyances, Cosmetic, TR
│   │   ├── tests/adversarial_threat.rs       # IDN/protocol/threat adversarial suite
│   │   └── src/
│   │       ├── lib.rs                        # 4-engine facade, surrogates & off-thread filter recompilation
│   │       ├── cosmetic.rs                   # Domain cosmetic CSS rules
│   │       ├── scriptlets.rs                 # Built-in TRUSTED_SCRIPTLET_PERMISSION scriptlets, Anti-FP, zero window.__aether*
│   │       ├── snapshot.rs                   # Fast warm binary snapshot metadata check & serialization
│   │       ├── threat.rs                     # Safe Browsing, RFC 3492 IDN guard & view-source/file guards
│   │       └── updater.rs                    # SSRF-safe 5-hop HTTPS redirect, 15 MiB bounded ETag/304 updater (X-Aether-No-Lan: 1)
│   ├── aether-tunnel/                        # Local HTTP/CONNECT proxy, DoH, DPI & Tor IP Tunnel (65 tests)
│   │   ├── Cargo.toml
│   │   ├── tests/integration_tests.rs
│   │   └── src/
│   │       ├── lib.rs                        # Tunnel supervisor, mode switching & HTTPS exit-IP probes
│   │       ├── proxy.rs                      # Local proxy, 64 KiB relay buffers, constant-time 407 auth & rate limiter
│   │       ├── doh.rs                        # Fail-closed DoH resolver + persistent HTTP/1.1 TLS DohConnPool
│   │       ├── dpi.rs                        # Fast Access DPI SNI splitting
│   │       ├── tor.rs                        # Embedded Arti/Tor IP Tunnel & X-Aether-First-Party circuit isolation
│   │       ├── upstream.rs                   # Custom upstream proxy & fail-closed DoH dialer
│   │       └── security.rs                   # Short/octal/hex IPv4, Teredo, self-loop & cloud metadata defense
│   ├── aether-vault/                         # Pure-Rust Encrypted Password Vault Pro v2 (30 tests)
│   │   ├── Cargo.toml
│   │   ├── tests/adversarial_envelope.rs
│   │   └── src/
│   │       ├── lib.rs                        # Vault API, DPAPI-pepper-bound vault.lockout.json MAC, monotonic lock, v1->v2
│   │       ├── crypto.rs                     # AES-256-GCM + AAD + scrypt (log_n=17) + HMAC-SHA256 + zeroize
│   │       └── totp.rs                       # RFC 6238 TOTP 2FA generator
│   ├── aether-shell-native/                  # Phase 3.0 Native Rust Chrome Shell foundation (6 tests)
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs, layout.rs, hit_test.rs, compositor.rs, theme.rs, bench.rs
│   └── aether-app/                           # Native Windows executable (aether-browser.exe — 273 tests)
│       ├── Cargo.toml                        # Features: `require-release-signing`
│       ├── build.rs                          # WebView2Loader staging + MSVC rc.exe (windres fallback) icon embed
│       └── src/
│           ├── main.rs                       # Entry point, CLI dispatch & adaptive Condvar background ticker
│           ├── app_runtime.rs                # tao event loop orchestration & Condvar wakeup
│           ├── assets.rs                     # rust-embed aether-chrome://localhost + strict CSP + 256-entry favicon LRU cache
│           ├── browser/                      # Modular engine: focus_cutouts, forgetful, fullscreen_split, ipc_data, ipc_media_ai, ipc_router, ipc_security, ipc_sync, ipc_tabs, ipc_tab_groups, ipc_tunnel, ipc_vault, ipc_workspaces, layout_chrome, process_attribution, proxy_record, session_lifecycle, session_restore, shortcuts_handler, tab_health, tab_lifecycle, tab_ops, tab_suspension, tab_transfer, tab_webview_factory, telemetry_worker, window_bounds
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
│           ├── webview2_hooks/               # Modular WebView2 COM hooks (accelerators, cdp, context_menu, cutouts, downloads, ipc_bridge, navigation_gate, permissions, process_info, resource_filter, security_cert, tab_hooks, theme_eco)
│           ├── window_manager.rs             # Multi-window manager (isolated persist:chrome + workspace WebContexts)
│           └── window_subclass.rs            # Win32 HWND subclassing
├── fuzz/                                     # 4 cargo-fuzz / libFuzzer targets + corpora
│   ├── Cargo.toml
│   ├── corpus/                               # Seed corpora for all 4 targets
│   └── fuzz_targets/                         # fuzz_net_ssrf.rs, fuzz_omnibox.rs, fuzz_shield_threat.rs, fuzz_vault_envelope.rs
├── scripts/
│   ├── ui-e2e-gate.ps1                       # Automated 8/8 real-window Windows UI E2E gate
│   └── sign-release-ed25519.mjs              # Ed25519 SHA256SUMS.txt release signing helper
├── src/
│   ├── shared/
│   │   ├── types.ts                          # Canonical domain interfaces (1:1 with aether-core::models)
│   │   ├── security-types.ts                 # Shield, Tunnel, Permissions, Vault Pro, Hello, Sync & Audit types
│   │   ├── ipc.ts                            # Canonical IPC_INVOKE, IPC_EVENTS & AetherAPI contracts
│   │   ├── shortcuts.ts                      # Canonical keyboard shortcut catalog
│   │   └── constants.ts                      # APP_VERSION 2.9.2, Eco presets, Default settings/engines/apps
│   └── renderer/
│       └── src/
│           ├── App.tsx                       # Shell, shortcuts, gestures, OverlayCutoutSync, conditional overlays
│           ├── index.css                     # Aura Glass + Eco tokens; .eco-reduced-motion restricted to Ultra-Eco / reduced-motion
│           ├── store/                        # 29 granular split React contexts (incl. TabMetricsContext, BookmarksActionsContext)
│           ├── services/                     # aetherClient.ts, nativeTransport.ts, previewFallback.ts, boostUtils.ts
│           ├── hooks/                        # useFocusTrap.ts, useMediaSessions.ts, useTabDrag.ts, useVirtualList.ts, useWindowDragHandle.ts
│           ├── utils/                        # clipboard.ts, downloadIcons.tsx, downloads.ts, format.ts, media.ts, navigation.ts, notesUtils.ts, theme.ts, workspace.ts
│           ├── i18n/                         # 5-locale (TR/EN/DE/FR/ES) 100%-parity localization
│           └── components/
│               ├── chrome/                   # HorizontalTabStrip, NavigationCluster, PrivateModeBadge, SiteFavicon, ToolbarPrimitives, WindowControls
│               ├── omnibox/                  # OmniboxActions, OmniboxSuggestions, omniboxUtils
│               ├── pages/                    # BookmarksPage, DownloadsPage, ErrorPage, HistoryPage, InternalPageRouter, NewTabPage, PerformancePage, SettingsPage, VaultPage, newtab/
│               ├── panels/                   # AiAssistantPanel, QuickNotesPanel, ReadingListPanel, SafeMarkdownPreview
│               ├── popovers/                 # BrowserMenuPopover, ControlCenterPopover, DownloadsPopover, EcoPopover, MediaHubPopover, PasswordPopover (1-click Hello unlock), ScreenshotPopover, ShieldPopover, SiteInfoPopover, TunnelPopover, WorkspacePopover, usePopoverAnchor
│               ├── settings/                 # AiImportSection, PrivacySecuritySection, SettingsPrimitives, ShortcutsSection, StartupUpdaterSection, SyncSection, ThemeAppearanceSection
│               ├── vault/                    # PasswordStrengthMeter, TotpCountdownRing, VaultChangePasswordModal, VaultEntryCard, VaultEntryForm, VaultGeneratorDrawer, VaultHealthPanel, VaultUnlockScreen, vaultUtils
│               └── *.tsx                     # AnchoredPopover, AuraCaptionBar, BookmarksBar, BoostPopover, Checkbox, ClearDataModal, CommandPalette, ErrorBoundary, FindBar, FloatingLayerPortal, FocusTimerPopover, GlassDrawer, ModalShell, Omnibox, OnboardingModal, PermissionPromptBanner, QrCodeModal, ReaderOverlay, RegionCaptureOverlay, Sidebar, SplitViewBar, StudioLayoutButton, TabContextMenu, TabGroupContextMenu, TabHoverCard, TabItem, TabSearchPopover, Titlebar, ToastContainer, ToggleSwitch, Toolbar, TranslatePopover, UnifiedIslandBar, UpdateBanner, VerticalTabBar, VisualTabSwitcher, ZenCommandIsland
├── tests/                                    # 42 Vitest test files (343 tests)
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

### 3.3 29 Granular Split React Contexts (`src/renderer/src/store/contexts.ts`)
To keep high-frequency telemetry, per-tab metrics, status-bar hover text, and omnibox/cutout updates isolated from chrome layout subtrees, renderer state is split across **29 granular slice contexts** (plus `ApiContext`, `I18nContext`, and legacy compatibility wrappers `SettingsContext` and `OverlayContext`; there is **no** monolithic `TelemetryContext`):

- **Settings Slice (3):** `SettingsCoreContext`, `BoostsContext`, `SettingsDispatchContext`.
- **Telemetry & Notifications Slice (7):** `MetricsContext`, `ShieldStatsContext`, `ToastActionsContext`, `ToastListContext`, `FocusTimerContext`, `StatusBarContext`, `TelemetryDispatchContext`.
- **Overlay & Cutouts Slice (6):** `OmniboxOverlayContext`, `OmniboxOverlayDispatchContext`, `CutoutVersionContext`, `AutofillOverlayContext`, `OverlayCoreContext`, `OverlayDispatchContext`.
- **Tabs & Auxiliary Slices (13):** `DownloadsContext`, `WindowStateContext`, `SiteSecurityContext`, `BookmarksContext`, `BookmarksActionsContext`, `FindResultContext`, `TranslateStatesContext`, `TabsCoreContext`, `TabsRefContext`, `TabMetricsContext`, `PermissionPromptContext`, `AppUpdateContext`, `TunnelContext`.

Decoupling **`TabMetricsContext`** (`event:tab-metrics-updated`) from `TabsCoreContext` ensures background CPU/RAM updates never trigger full tab-strip or toolbar re-renders, while **`aether-chrome://localhost/favicon/<hash>`** eliminates base64 favicon JSON churn across tab snapshots.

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
| `vault.enc.json` | `aether-vault` | **AES-256-GCM Encrypted (v2)** — Base64 `kdf.salt`, `verifier.{iv,ciphertext}`, per-entry `encrypted.{iv,ciphertext}` with AAD, and whole-vault HMAC-SHA256 `integrityMac` (NTFS user-only DACL) |
| `vault.hello.json` | `aether-app` | **Windows Hello v2** — `MS_PLATFORM_CRYPTO_PROVIDER` TPM-CNG RSA-2048 OAEP (`protection: "tpm-cng"`) or DPAPI fallback (`"dpapi-fallback"`), vault-salt-bound unlock payload |
| `vault.lockout.json` + local pepper | `aether-vault` | Persistent failed-attempt & lockout tracker protected by HMAC-SHA256 bound to a **DPAPI-sealed local pepper + vault header tag** |
| `sync` state (`AETHERSYNCSTATE1:`) | `aether-core` | DPAPI-sealed E2EE Sync passphrase/endpoint config & CRDT tombstones |
| `filter_lists/` & snapshot cache | `aether-shield` | Downloaded filter lists + fast binary snapshot cache with metadata verification |
| `Profiles/persist:chrome/` | `aether-app` | Isolated WebView2 user-data directory dedicated strictly to the privileged Chrome UI (`aether-chrome://localhost`) |
| `Profiles/<partition>/` | `aether-app` | Dedicated WebView2 user-data directories per non-private workspace container (`persist:personal`, `persist:work`, etc.) |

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
