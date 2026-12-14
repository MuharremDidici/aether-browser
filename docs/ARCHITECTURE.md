# Aether Browser v2 — System Architecture

**Version:** 2.6.8 (Native Rust + System WebView2 + 4-Engine `adblock-rust` + Aether Tunnel)  
**Host Stack:** Rust (`stable-x86_64-pc-windows-msvc` · `tao` · `wry` · `webview2-com` · `windows` · `adblock` · `aes-gcm` · `scrypt` · `zeroize` · `arti-client` · `sysinfo` · `rust-embed`)  
**Chrome UI Stack:** React 19 · TypeScript · Pure Vite 6 · Tailwind CSS (embedded into `aether-browser.exe` via `aether://localhost`)  
**Platform:** Windows 10 / 11 (x64)

---

## 1. Multi-Process Native Rust + WebView2 Architecture

Aether Browser v2 runs as a **single ~27–29 MB native Rust executable (`aether-browser.exe`)** orchestrating OS-native **Microsoft Edge WebView2** instances via `tao`, `wry`, and `webview2-com`. All legacy Electron v1 code (`src/main/`, `src/preload/`, `electron`, `electron-vite`) has been removed.

```mermaid
flowchart TB
    subgraph OS["Windows 10 / 11 OS Process Space"]
        subgraph RustHost["Native Rust Host Process (aether-browser.exe — ~27–29 MB)"]
            MAIN["crates/aether-app/src/main.rs<br/>tao Event Loop, Bootstrap, Compositor & Window Manager"]
            BROWSER["crates/aether-app/src/browser/<br/>Container WebContexts, Tabs, Split View, Cutouts, IPC Router"]
            HOOKS["crates/aether-app/src/webview2_hooks/<br/>Shield, Certs, Permissions, CDP Throttle/Screenshot, Cutouts, Media, Reader"]
            LIMITER["crates/aether-app/src/limiter.rs, installer.rs, updater.rs<br/>Win32 Job CPU Cap, EmptyWorkingSet, MOTW, Installer & Self-Updater"]
            CORE["crates/aether-core<br/>models/, storage/, secrets.rs (DPAPI), Hibernation, Importer, Omnibox, Telemetry"]
            SHIELD["crates/aether-shield<br/>4-Engine adblock-rust, Surrogates, 37+ Scriptlets, Updater, Snapshot Cache"]
            TUNNEL["crates/aether-tunnel<br/>Local HTTP/CONNECT Proxy, DoH, Fast Access DPI, Embedded Arti/Tor, SSRF Defense"]
            VAULT["crates/aether-vault<br/>AES-256-GCM + AAD + scrypt (N=2^17) + HMAC-SHA256 + zeroize + TOTP"]
            EMBED["crates/aether-app/src/assets.rs<br/>rust-embed serves out/renderer/ over aether://localhost"]
        end

        subgraph ChromeWV["Chrome UI WebView2 (Privileged aether://localhost Origin)"]
            REACT["React 19 + Tailwind Aura Glass + Eco UI<br/>27 Granular Split Contexts + Win32 OverlayCutoutSync"]
            CLIENT["aetherClient.ts<br/>Native WebView2 JSON-RPC Bridge (window.ipc)"]
            REACT <--> CLIENT
        end

        subgraph Containers["Isolated Per-Workspace WebView2 Containers (OS AppContainer Sandbox)"]
            C1["Personal (persist:personal)<br/>Active & Split Tabs"]
            C2["Work / Research (persist:work, persist:research)<br/>Dedicated WebContext Data Dirs (Profiles/)"]
            C3["Background Suspended Tabs<br/>ICoreWebView2_3::TrySuspend() — 0% CPU/GPU"]
            C4["Private Container (private:ephemeral)<br/>Temp Data Dir + Orphan Sweep on Startup/Exit"]
            C5["Hibernated Tabs<br/>DESTROYED — 0 MB Renderer RAM"]
        end
    end

    EMBED -->|"aether://localhost/index.html + Strict CSP"| ChromeWV
    CLIENT <-->|"JSON-RPC postMessage / __aetherResolve / __aetherEmit"| BROWSER
    MAIN --> BROWSER
    BROWSER --> CORE
    BROWSER --> SHIELD
    BROWSER --> TUNNEL
    BROWSER --> VAULT
    BROWSER --> LIMITER
    BROWSER --> HOOKS
    HOOKS -->|"add_WebResourceRequested (Surrogates / 204)<br/>NavigationStarting, PermissionRequested, SetWindowRgn Cutouts, CDP"| Containers
```

### Key Architectural Pillars
1. **Zero Bundled Chromium / Zero Node.js:** Windows 10/11 ships with the evergreen Edge WebView2 runtime shared at the OS level, cutting baseline RAM by **60%–75%** and shrinking the Aether binary to **~27–29 MB**.
2. **Real Per-Workspace Containers:** `crates/aether-app/src/browser/` maintains per-workspace `WebContext` instances keyed by workspace partition (`persist:personal`, `persist:work`, `persist:research`, `private:ephemeral`), isolating cookies, IndexedDB, localStorage, and cache under `Profiles/<partition>/`. Private containers use ephemeral temp directories cleaned on close and orphan-swept on startup.
3. **True OS-Level Suspension & Active Resource Limiters:** `ICoreWebView2_3::TrySuspend()` freezes idle background tabs at **0% CPU/GPU** (after the Eco delay, sparing audio/pinned/active tabs), while `limiter.rs` enforces real Windows Job Object CPU caps, `EmptyWorkingSet` trimming, `SetMemoryUsageTargetLevel(LOW)`, and CDP `Network.emulateNetworkConditions` bandwidth caps.
4. **4-Engine Network + Scriptlet Shield with `< 5 ms` Snapshot Cache:** `aether-shield` runs four isolated `adblock-rust` engines behind a `RwLock` with binary snapshot serialization, full third-party iframe blocking, `$redirect` surrogates, and 37+ all-frame scriptlets.
5. **Isolated Aether Tunnel (`crates/aether-tunnel`):** Provides a local authenticated HTTP/CONNECT proxy supporting Off, DoH, Fast Access DPI SNI splitting, embedded Arti/Tor, and custom upstream proxy modes with strict SSRF/loopback/cloud-metadata defense, protected by a per-session random `(proxy_auth_realm, proxy_auth_password)` and `ICoreWebView2_10::add_BasicAuthenticationRequested` scoped strictly to `Basic realm="{realm}"`.
6. **Multi-Window & Profile Safety:** `StorageManager::try_new` acquires an exclusive OS `profile.lock` on the profile directory before loading state, `AppRuntime::mounted_partitions` refcounting + `pending_partition_wipes` prevent deleting workspace partitions mounted in sibling windows, and `UserEvent` broadcasts keep settings, workspaces, tab groups, and clear-data state synchronized across windows.

---

## 2. Cargo Workspace & Repository Structure

```text
aether-browser/
├── Cargo.toml                                # Rust Cargo workspace root
├── vite.config.ts                            # Pure Vite 6 config -> out/renderer/
├── vitest.config.ts                          # Vitest test runner config
├── tsconfig.json / tsconfig.web.json / tsconfig.test.json / tsconfig.node.json
├── package.json                              # Zero Electron deps (React 19, Vite, Tailwind, Vitest)
├── crates/
│   ├── aether-core/                          # Pure-Rust browser engine logic
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── models/                       # CamelCase Serde models (data, security, settings, tabs, telemetry)
│   │       ├── storage/                      # 250ms debounced async atomic JSON writer + crash sentinel
│   │       ├── secrets.rs                    # DPAPI encrypted secret envelope (aiApiKey in settings.json)
│   │       ├── hibernation.rs                # Smart TrySuspend, Hibernation & RAM-limit selection
│   │       ├── importer.rs                   # Chrome/Edge/Brave/Opera/Opera GX/Firefox profile importer
│   │       ├── layout.rs                     # compute_split_bounds() single & dual pane geometry
│   │       ├── net.rs                        # Shared PUBLIC_SUFFIXES, IP/CIDR/SSRF & host normalization helpers
│   │       ├── omnibox.rs                    # Strict URL/localhost/custom-engine/bangs + safe calc
│   │       └── telemetry.rs                  # Aether-PID-scoped sysinfo CPU/RAM telemetry
│   ├── aether-shield/                        # 4-engine adblock-rust Shield & Privacy engine
│   │   ├── Cargo.toml
│   │   ├── filters/                          # Bundled EasyList, EasyPrivacy, Malware, Annoyances, Cosmetic, TR
│   │   └── src/
│   │       ├── lib.rs                        # 4-engine facade & surrogates
│   │       ├── cosmetic.rs                   # Domain cosmetic CSS rules
│   │       ├── scriptlets.rs                 # 37+ uBO/Brave scriptlets, YouTube cleaner, all-frame Anti-FP
│   │       ├── snapshot.rs                   # < 5 ms binary snapshot cache
│   │       ├── threat.rs                     # Safe Browsing, RFC 3492 IDN guard & view-source/file guards
│   │       └── updater.rs                    # SSRF-safe 5-hop HTTPS redirect, 15 MiB bounded ETag/304 updater
│   ├── aether-tunnel/                        # Local HTTP/CONNECT proxy, DoH, DPI bypass & embedded Tor
│   │   ├── Cargo.toml
│   │   ├── tests/                            # Tunnel integration tests
│   │   └── src/
│   │       ├── lib.rs                        # Tunnel supervisor, mode switching & HTTPS exit-IP probes
│   │       ├── proxy.rs                      # Local HTTP/CONNECT server + constant-time Proxy-Authorization (407)
│   │       ├── doh.rs                        # Fail-closed DNS-over-HTTPS resolver
│   │       ├── dpi.rs                        # Fast Access DPI SNI splitting
│   │       ├── tor.rs                        # Embedded Arti/Tor client & circuit rotation
│   │       ├── upstream.rs                   # Custom upstream proxy & fail-closed DoH dialer
│   │       └── security.rs                   # Short/octal/hex IPv4, loopback, self-loop & cloud metadata defense
│   ├── aether-vault/                         # Pure-Rust Encrypted Password Vault Pro
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs                        # Vault API, persistent vault.lockout.json, monotonic auto-lock, v1->v2 migration
│   │       ├── crypto.rs                     # AES-256-GCM + AAD + scrypt (N=2^17) + HMAC-SHA256 + zeroize
│   │       └── totp.rs                       # RFC 6238 TOTP 2FA generator
│   └── aether-app/                           # Native Windows executable (aether-browser.exe)
│       ├── Cargo.toml
│       ├── build.rs                          # WebView2Loader staging + MSVC rc.exe (windres fallback) icon embed
│       └── src/
│           ├── main.rs                       # Entry point & CLI dispatch
│           ├── app_runtime.rs                # tao event loop orchestration
│           ├── assets.rs                     # rust-embed aether://localhost protocol + strict CSP
│           ├── browser/                      # Modular Container, Tab/Split, Focus/Cutouts, IPC routers (ipc_tunnel, ipc_vault, ipc_security, ipc_media_ai, etc.)
│           ├── compositor.rs                 # Native DWM Mica/corner/GDI brush compositor
│           ├── events.rs                     # Typed UserEvent channel for async callbacks -> main thread
│           ├── event_dispatch.rs             # Window & tray event dispatcher
│           ├── installer.rs                  # Native Windows per-user installer, shortcuts & registry registration
│           ├── instance_bootstrap.rs         # Single-instance named pipe & startup CLI handoff
│           ├── limiter.rs                    # Win32 Job Object CPU cap, EmptyWorkingSet, MOTW, ShellExecuteW, wide-string helpers
│           ├── locale_strings.rs             # Native OS UI localized strings
│           ├── translator.rs                 # In-place page & snippet translator (with Private-mode guards)
│           ├── updater.rs                    # Native GitHub Releases checker, FILE_SHARE_READ TOCTOU-safe updater
│           ├── user_event_dispatch.rs        # Typed UserEvent dispatcher
│           ├── user_event_ops.rs             # Async UserEvent operation handlers
│           ├── webview2_hooks/               # Modular WebView2 COM hooks (navigation_gate, resource_filter, cutouts, security_cert, permissions, cdp, downloads, theme_eco, etc.)
│           ├── window_manager.rs             # Multi-window manager
│           └── window_subclass.rs            # Win32 HWND subclassing (non-client/snap/focus handling)
├── src/
│   ├── shared/
│   │   ├── types.ts                          # Canonical domain interfaces (1:1 with aether-core::models)
│   │   ├── security-types.ts                 # Shield, Tunnel, Permissions, Vault Pro, TOTP & Health types
│   │   ├── ipc.ts                            # Canonical IPC_INVOKE, IPC_EVENTS & AetherAPI contracts
│   │   └── constants.ts                      # APP_VERSION 2.6.8, Eco presets, Default settings/engines/apps
│   └── renderer/
│       └── src/
│           ├── App.tsx                       # Shell, shortcuts, mouse gestures, OverlayCutoutSync, conditional overlays
│           ├── index.css                     # Aura Glass + Eco theme tokens, glass surfaces & reduced-motion fallbacks
│           ├── store/                        # 27 granular React contexts (contexts.ts, auxiliaryProviders.tsx, useBrowserStore.tsx, tabIslands.ts, types.ts)
│           ├── services/                     # aetherClient.ts, nativeTransport.ts, previewFallback.ts, boostUtils.ts
│           ├── hooks/                        # useFocusTrap.ts, useMediaSessions.ts, useTabDrag.ts, useVirtualList.ts, useWindowDragHandle.ts
│           ├── utils/                        # clipboard.ts, downloadIcons.tsx, downloads.ts, format.ts, media.ts, navigation.ts, notesUtils.ts, theme.ts, workspace.ts
│           ├── i18n/                         # 5-locale (TR/EN/DE/FR/ES) instant localization
│           └── components/
│               ├── chrome/                   # HorizontalTabStrip, NavigationCluster, PrivateModeBadge, SiteFavicon, ToolbarPrimitives, WindowControls
│               ├── omnibox/                  # OmniboxActions, OmniboxSuggestions, omniboxUtils
│               ├── pages/                    # BookmarksPage, DownloadsPage, ErrorPage, HistoryPage, InternalPageRouter, NewTabPage, PerformancePage, SettingsPage, VaultPage, newtab/
│               ├── panels/                   # AiAssistantPanel, QuickNotesPanel, ReadingListPanel, SafeMarkdownPreview
│               ├── popovers/                 # BrowserMenuPopover, ControlCenterPopover, DownloadsPopover, EcoPopover, MediaHubPopover, PasswordPopover, ScreenshotPopover, ShieldPopover, SiteInfoPopover, TunnelPopover, WorkspacePopover, usePopoverAnchor
│               ├── settings/                 # AiImportSection, PrivacySecuritySection, SettingsPrimitives, ShortcutsSection, StartupUpdaterSection, ThemeAppearanceSection
│               ├── vault/                    # PasswordStrengthMeter, TotpCountdownRing, VaultChangePasswordModal, VaultEntryCard, VaultEntryForm, VaultGeneratorDrawer, VaultHealthPanel, VaultUnlockScreen, vaultUtils
│               └── *.tsx                     # AnchoredPopover, AuraCaptionBar, BookmarksBar, BoostPopover, Checkbox, ClearDataModal, CommandPalette, ErrorBoundary, FindBar, FloatingLayerPortal, FocusTimerPopover, GlassDrawer, ModalShell, Omnibox, PermissionPromptBanner, QrCodeModal, ReaderOverlay, RegionCaptureOverlay, Sidebar, SplitViewBar, StudioLayoutButton, TabContextMenu, TabGroupContextMenu, TabHoverCard, TabItem, TabSearchPopover, Titlebar, ToastContainer, ToggleSwitch, Toolbar, TranslatePopover, UnifiedIslandBar, UpdateBanner, VerticalTabBar, VisualTabSwitcher, ZenCommandIsland
├── tests/                                    # Vitest unit tests (shared contracts, aetherClient, format/theme, i18n)
└── docs/                                     # PRD, Architecture, Security & Performance documentation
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
   - Strictly attached **only** to the privileged Chrome UI WebView (`aether://localhost/index.html`). Untrusted web tabs **never** have the `wry` JSON-RPC `ipc_handler` attached.
   - Dispatches `channel` to `aether-core`, `aether-shield`, `aether-tunnel`, `aether-vault`, `limiter.rs`, `updater.rs`, `installer.rs`, or `webview2_hooks/`.
3. **Response (Rust → Renderer):**
   Rust resolves the promise on the Chrome UI WebView:
   ```ts
   window.__aetherResolve(id, ok, payload);
   ```
4. **Push Events (Rust → Renderer):**
   Live state updates (tabs, groups, workspaces, split view, window state, settings, metrics, downloads, shield stats, blocked requests, find results, shortcuts, status bar, overlay dismissal, translate state, vault status/prompts/autofill, permission prompts, app updates, tunnel status, tab drop previews) push via:
   ```ts
   window.__aetherEmit(channel, payload);
   ```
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
| `vault:*` / `clipboard:*` | `vault:get-status`, `vault:setup`, `vault:unlock`, `vault:lock`, `vault:set-auto-lock`, `vault:change-master-password`, `vault:list`, `vault:get`, `vault:save`, `vault:delete`, `vault:generate-password`, `vault:totp`, `vault:health`, `vault:check-breaches`, `vault:commit-prompt`, `vault:dismiss-prompt`, `vault:fill-tab`, `vault:autofill-state`, `clipboard:write-sensitive`, `clipboard:clear-if-matches` |
| `bookmarks:*` / `history:*` / `downloads:*` / `shell:*` / `dialog:*` / `settings:*` | `bookmarks:list/add/remove/update/reorder/rename-folder/delete-folder/is-bookmarked/export-html/import-html`, `history:query/delete/delete-domain/delete-batch/clear`, `downloads:list/pause/resume/cancel/delete/open/show-in-folder/clear-completed`, `shell:show-file-in-folder`, `dialog:pick-folder`, `settings:get`, `settings:update` |
| `boosts:*` / `reading-list:*` / `notes:*` / `sessions:*` / `session:*` | `boosts:list/save/delete`, `reading-list:list/add/toggle-read/delete`, `notes:get`, `notes:save`, `sessions:list/save/restore/delete`, `session:restore-crash` |
| `importer:*` / `media:*` / `ai:*` | `importer:detect`, `importer:run`, `media:list`, `media:control`, `ai:chat`, `ai:summarize-tab`, `ai:list-models`, `ai:cancel` |

### 3.3 27 Granular Split React Contexts (`src/renderer/src/store/`)
To prevent high-frequency telemetry ticks, status-bar hover updates, or omnibox/cutout ticks from re-rendering unrelated UI subtrees, renderer state is split across **27 granular React contexts** (plus `ApiContext`, `I18nContext`, and legacy compatibility `SettingsContext` / `OverlayContext`; there is **no** monolithic `TelemetryContext`):

- **Settings Slice (3):** `SettingsCoreContext`, `BoostsContext`, `SettingsDispatchContext` (composed by `useSettings()`, `useSettingsCore()`, `useBoosts()`, `useSettingsDispatch()`).
- **Telemetry & Notifications Slice (7):** `MetricsContext`, `ShieldStatsContext`, `ToastActionsContext`, `ToastListContext`, `FocusTimerContext`, `StatusBarContext`, `TelemetryDispatchContext` (composed lazily by `useTelemetry()` or consumed individually via `useMetrics()`, `useShieldStats()`, `useStatusBar()`, etc.).
- **Overlay & Cutouts Slice (6):** `OmniboxOverlayContext`, `OmniboxOverlayDispatchContext`, `CutoutVersionContext`, `AutofillOverlayContext`, `OverlayCoreContext`, `OverlayDispatchContext`.
- **Tabs & Auxiliary Slices (11):** `DownloadsContext`, `WindowStateContext`, `SiteSecurityContext`, `BookmarksContext`, `FindResultContext`, `TranslateStatesContext`, `TabsCoreContext`, `TabsRefContext`, `PermissionPromptContext`, `AppUpdateContext`, `TunnelContext`.

---

## 4. Data Persistence Schemas

All persistent state is stored under `%APPDATA%\AetherBrowser\` by `crates/aether-core/src/storage/` using a **250 ms debounced background writer thread** (`aether-storage-writer`) with **atomic write-then-rename** (`*.tmp` → `std::fs::rename`) and synchronous `flush()` on clean shutdown. All JSON keys use `#[serde(rename_all = "camelCase")]`.

| File | Owner Crate | Format / Encryption |
| :--- | :--- | :--- |
| `settings.json` | `aether-core` | Plaintext JSON (`BrowserSettings`, incl. embedded `eco`, `shield`, `tunnel`, `resourceLimiter`, `ntpWidgets`, `sidebarApps`, AI config; `aiApiKey` encrypted via Windows **DPAPI** in `secrets.rs`) |
| `workspaces.json` | `aether-core` | Plaintext JSON (`Workspace[]`: Personal, Work, Research, Private + user containers) |
| `groups.json` | `aether-core` | Plaintext JSON (`TabGroup[]`) |
| `session.json` | `aether-core` | Plaintext JSON (`SessionData` with `closedTabs`, excludes Private workspaces) |
| `session.active` | `aether-core` | Crash-recovery sentinel file created on startup and deleted on clean exit |
| `profile.lock` | `aether-core` | Exclusive OS file lock held by `StorageManager::try_new` while the profile is active |
| `session-snapshots.json` | `aether-core` | Plaintext JSON (`SessionSnapshot[]` user-saved sessions) |
| `bookmarks.json` | `aether-core` | Plaintext JSON (`Bookmark[]`, plus Netscape HTML import/export) |
| `history.json` | `aether-core` | Plaintext JSON (`HistoryEntry[]`, capped at 5,000, O(1) move-to-front, excludes Private) |
| `permissions.json` | `aether-core` | Plaintext JSON (`SitePermissionEntry[]` per-origin allow/deny/ask decisions) |
| `downloads.json` | `aether-core` | Plaintext JSON (`DownloadItem[]` with SHA-256 digests and danger metadata) |
| `boosts.json` | `aether-core` | Plaintext JSON (`Record<host, SiteBoostConfig>` with compiled CSS snapshot) |
| `reading-list.json` | `aether-core` | Plaintext JSON (`ReadingListItem[]`) |
| `notes.json` | `aether-core` | Plaintext JSON string (Quick Notes) |
| `vault.enc.json` | `aether-vault` | **AES-256-GCM Encrypted (v2)** — Base64 `kdf.salt`, `verifier.{iv,ciphertext}`, per-entry `encrypted.{iv,ciphertext}` with AAD, and whole-vault HMAC-SHA256 `integrityMac` |
| `vault.lockout.json` | `aether-vault` | Plaintext JSON tracking failed unlock attempts & exponential lockout timestamps across restarts |
| `filter_lists/` & snapshot cache | `aether-shield` | Downloaded EasyList/EasyPrivacy/uBlock/AdGuard TR/Peter Lowe lists + `< 5 ms` serialized `adblock-rust` binary snapshot cache |
| `Profiles/<partition>/` | `aether-app` | Dedicated WebView2 user-data directories per non-private workspace container (capitalized `Profiles/`) |

---

## 5. Core State Machines

### 5.1 Two-Tier Tab Suspension & Hibernation Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Active: Tab Created / Focused

    Active --> BackgroundLive: Another Tab Focused
    BackgroundLive --> Active: User Clicks Tab

    BackgroundLive --> Suspended: Idle >= trySuspendDelaySecs\n(Not Active, Split, Pinned, Audible, Internal, about:blank)\nICoreWebView2_3::TrySuspend() -> 0% CPU/GPU
    Suspended --> Active: User Clicks Tab\nICoreWebView2_3::Resume() (<25ms)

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
- **Win32 Cutout Region Clipping (`window:set-overlay-cutouts`):** Floating Chrome UI overlays (popovers, omnibox dropdown, context menus, status pill, toasts, Zen command island) remain live over 60 FPS video without hiding child WebViews. `OverlayCutoutSync` (`App.tsx`) tracks `[data-aether-cutout="true"]` rects via `ResizeObserver` / `MutationObserver` and sends them over `window:set-overlay-cutouts`; Rust (`webview2_hooks/cutouts.rs` & `browser/focus_cutouts.rs`) applies GDI `CreateRoundRectRgn` / `CombineRgn(RGN_DIFF)` / `SetWindowRgn` cutouts directly on visible child WebView2 HWNDs (and skips redundant updates via signature caching).
- **Full-Viewport Overlays (`window:set-overlay-visible`):** Only full-viewport modal overlays (`ReaderOverlay` and `RegionCaptureOverlay`) hide child WebView2 surfaces via `window:set-overlay-visible(true)`.
- **Cancellable AI Streaming (`ai:cancel`):** `ipc_media_ai.rs` tracks in-flight AI requests with per-request `Arc<AtomicBool>` flags so `ai:cancel` aborts pending HTTP calls and chunked stream reads cleanly without leaking state.
- **Single Pane:** Active child `WebView2` receives `{ x, y, width, height }`.
- **Split View (`divider = 4px`):**
  - `left_w = floor((width - 4) * clamp(ratio, 0.20, 0.80))`
  - `right_w = width - 4 - left_w`
  - Left `WebView2`: `{ x, y, width: left_w, height }`
  - Right `WebView2`: `{ x: x + left_w + 4, y, width: right_w, height }`
