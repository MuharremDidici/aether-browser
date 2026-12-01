# Aether Browser v2 — System Architecture

**Version:** 2.0 (Native Rust + System WebView2 + 4-Engine `adblock-rust`)  
**Host Stack:** Rust (`stable-x86_64-pc-windows-msvc` · `tao` · `wry` · `webview2-com` · `windows` · `adblock` · `aes-gcm` · `scrypt` · `zeroize` · `sysinfo` · `rust-embed`)  
**Chrome UI Stack:** React 19 · TypeScript · Pure Vite 6 · Tailwind CSS (embedded into `aether-browser.exe` via `aether://localhost`)  
**Platform:** Windows 10 / 11 (x64)

---

## 1. Multi-Process Native Rust + WebView2 Architecture

Aether Browser v2 runs as a **single ~10–15 MB native Rust executable (`aether-browser.exe`)** orchestrating OS-native **Microsoft Edge WebView2** instances via `tao`, `wry`, and `webview2-com`. All legacy Electron v1 code (`src/main/`, `src/preload/`, `electron`, `electron-vite`) has been removed.

```mermaid
flowchart TB
    subgraph OS["Windows 10 / 11 OS Process Space"]
        subgraph RustHost["Native Rust Host Process (aether-browser.exe — ~10-15 MB)"]
            MAIN["crates/aether-app/src/main.rs<br/>tao Event Loop & Background Telemetry Thread"]
            BROWSER["crates/aether-app/src/browser.rs<br/>Container WebContexts, Tabs, Split View, IPC Router"]
            HOOKS["crates/aether-app/src/webview2_hooks.rs<br/>Shield, Permissions, CDP Throttle/Screenshot, Media, Reader"]
            LIMITER["crates/aether-app/src/limiter.rs<br/>Win32 Job CPU Cap, EmptyWorkingSet, MOTW, ShellExecuteW"]
            CORE["crates/aether-core<br/>Models, Hibernation, Importer, Layout, Omnibox, Async Storage, Telemetry"]
            SHIELD["crates/aether-shield<br/>4-Engine adblock-rust, Surrogates, 37+ Scriptlets, Updater, Snapshot Cache"]
            VAULT["crates/aether-vault<br/>AES-256-GCM + AAD + scrypt (N=2^17) + HMAC-SHA256 + zeroize + TOTP"]
            EMBED["crates/aether-app/src/assets.rs<br/>rust-embed serves out/renderer/ over aether://localhost"]
        end

        subgraph ChromeWV["Chrome UI WebView2 (Privileged aether://localhost Origin)"]
            REACT["React 19 + Tailwind Zero-GPU UI<br/>Split Contexts (Settings/Telemetry/Overlay/Tabs)"]
            CLIENT["aetherClient.ts<br/>Native WebView2 JSON-RPC Bridge (window.ipc)"]
            REACT <--> CLIENT
        end

        subgraph Containers["Isolated Per-Workspace WebView2 Containers (OS AppContainer Sandbox)"]
            C1["Personal (persist:personal)<br/>Active & Split Tabs"]
            C2["Work / Research (persist:work, persist:research)<br/>Dedicated WebContext Data Dirs"]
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
    BROWSER --> VAULT
    BROWSER --> LIMITER
    BROWSER --> HOOKS
    HOOKS -->|"add_WebResourceRequested (Surrogates / 204)<br/>NavigationStarting, PermissionRequested, CDP"| Containers
```

### Key Architectural Pillars
1. **Zero Bundled Chromium / Zero Node.js:** Windows 10/11 ships with the evergreen Edge WebView2 runtime shared at the OS level, cutting baseline RAM by **60%–75%** and shrinking the Aether binary to **~10–15 MB**.
2. **Real Per-Workspace Containers:** `browser.rs` maintains a `HashMap<String, WebContext>` keyed by workspace partition (`persist:personal`, `persist:work`, `persist:research`, `private:ephemeral`), isolating cookies, IndexedDB, localStorage, and cache between workspaces. Private containers use ephemeral temp directories cleaned on close and orphan-swept on startup.
3. **True OS-Level Suspension & Active Resource Limiters:** `ICoreWebView2_3::TrySuspend()` freezes idle background tabs at **0% CPU/GPU** (after the Eco delay, sparing audio/pinned/active tabs), while `limiter.rs` enforces real Windows Job Object CPU caps, `EmptyWorkingSet` trimming, `SetMemoryUsageTargetLevel(LOW)`, and CDP `Network.emulateNetworkConditions` bandwidth caps.
4. **4-Engine Network + Scriptlet Shield with `< 5 ms` Snapshot Cache:** `aether-shield` runs four isolated `adblock-rust` engines behind a `RwLock` with binary snapshot serialization, full third-party iframe blocking, `$redirect` surrogates, and 37+ all-frame scriptlets.

---

## 2. Cargo Workspace & Repository Structure

```text
aether-browser/
├── Cargo.toml                                # Rust Cargo workspace root
├── vite.config.ts                            # Pure Vite 6 config -> out/renderer/
├── tsconfig.web.json                         # TypeScript config for src/shared + src/renderer
├── package.json                              # Zero Electron deps (React 19, Vite, Tailwind, Vitest)
├── crates/
│   ├── aether-core/                          # Pure-Rust browser engine logic
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── models.rs                     # CamelCase Serde models matching src/shared/types.ts
│   │       ├── hibernation.rs                # Smart TrySuspend, Hibernation & RAM-limit selection
│   │       ├── importer.rs                   # Chrome/Edge/Brave/Opera/Opera GX/Firefox profile importer
│   │       ├── layout.rs                     # compute_split_bounds() single & dual pane geometry
│   │       ├── omnibox.rs                    # Strict URL/localhost/custom-engine/bangs + safe calc
│   │       ├── storage.rs                    # 250ms debounced async atomic JSON writer + crash sentinel
│   │       └── telemetry.rs                  # Aether-PID-scoped sysinfo CPU/RAM telemetry
│   ├── aether-shield/                        # 4-engine adblock-rust Shield & Privacy engine
│   │   ├── Cargo.toml
│   │   ├── filters/                          # Bundled EasyList, EasyPrivacy, Malware, Annoyances, Cosmetic, TR
│   │   └── src/
│   │       ├── lib.rs                        # 4-engine facade, surrogates, snapshot cache, IDN/Safe Browsing
│   │       ├── scriptlets.rs                 # 37+ uBO/Brave scriptlets, YouTube cleaner, all-frame Anti-FP
│   │       └── updater.rs                    # 15 MiB bounded ETag/304 filter list updater
│   ├── aether-vault/                         # Pure-Rust Encrypted Password Vault Pro
│   │   ├── Cargo.toml
│   │   └── src/
│   │       └── lib.rs                        # AES-256-GCM + AAD + scrypt (N=2^17) + HMAC-SHA256 + zeroize + TOTP + Health
│   └── aether-app/                           # Native Windows executable (aether-browser.exe)
│       ├── Cargo.toml
│       ├── build.rs                          # WebView2Loader staging + MSVC rc.exe (windres fallback) icon embed
│       └── src/
│           ├── main.rs                       # tao frameless window, wry Chrome UI, background telemetry thread
│           ├── assets.rs                     # rust-embed aether://localhost protocol + strict CSP
│           ├── browser.rs                    # Containers, Tab/Split lifecycle, IPC router, AI/Media/Importer
│           ├── events.rs                     # Typed UserEvent channel for async callbacks -> main thread
│           ├── limiter.rs                    # Win32 Job Object CPU cap, EmptyWorkingSet, MOTW, ShellExecuteW
│           ├── translator.rs                 # In-place page & selection text translation
│           └── webview2_hooks.rs             # WebView2 COM hooks (Shield, Permissions, CDP, Media, Reader, DoH)
├── src/
│   ├── shared/
│   │   ├── types.ts                          # Canonical domain interfaces (1:1 with aether-core::models)
│   │   ├── security-types.ts                 # Shield, Permissions, Vault Pro, TOTP & Health types
│   │   ├── ipc.ts                            # Canonical IPC_INVOKE, IPC_EVENTS & AetherAPI contracts
│   │   └── constants.ts                      # APP_VERSION 2.0.0, Eco presets, Default settings/engines/apps
│   └── renderer/
│       └── src/
│           ├── App.tsx                       # Split-context shell, shortcuts, mouse gestures, conditional overlays
│           ├── index.css                     # Zero-GPU matte theme tokens & .surface-popover utilities
│           ├── store/useBrowserStore.tsx     # Granular Settings / Telemetry / Overlay / Tabs contexts
│           ├── services/aetherClient.ts      # WebView2 JSON-RPC bridge + dev/test preview fallback
│           ├── i18n/                         # 5-locale (TR/EN/DE/FR/ES) instant localization
│           └── components/
│               ├── pages/                    # NewTab, Performance, Vault, Settings, History, Bookmarks, Downloads, Router
│               ├── panels/                   # AiAssistantPanel, QuickNotesPanel, ReadingListPanel
│               ├── popovers/                 # Shield, Eco, SiteInfo, Workspace, MediaHub, Screenshot, BrowserMenu
│               └── *.tsx                     # Titlebar, Toolbar, Omnibox, Tabs, ReaderOverlay, CommandPalette, Modals
├── tests/                                    # Vitest unit tests (shared contracts, aetherClient, format/theme, i18n)
└── docs/                                     # PRD, Architecture, Security & Performance documentation
```

---

## 3. Canonical JSON-RPC IPC Contract & React Store Architecture

### 3.1 Native Rust ↔ Chrome UI Transport (`aetherClient.ts` ↔ `browser.rs`)
1. **Request (Renderer → Rust):**
   `aetherClient.ts` assigns a unique request ID (`rpc_<seq>`) with a 30 s timeout and sends:
   ```ts
   window.ipc.postMessage(JSON.stringify({ id, channel, args }));
   ```
2. **Dispatch (Rust `wry` `ipc_handler`):**
   - Strictly attached **only** to the privileged Chrome UI WebView (`aether://localhost/index.html`). Untrusted web tabs **never** have the `wry` JSON-RPC `ipc_handler` attached.
   - Dispatches `channel` to `aether-core`, `aether-shield`, `aether-vault`, `limiter.rs`, or `webview2_hooks.rs`.
3. **Response (Rust → Renderer):**
   Rust resolves the promise on the Chrome UI WebView:
   ```ts
   window.__aetherResolve(id, ok, payload);
   ```
4. **Push Events (Rust → Renderer):**
   Live state updates (tabs, groups, workspaces, split view, metrics, shield stats, blocked requests, downloads, find results, shortcuts, status bar, translate state, context menus) push via:
   ```ts
   window.__aetherEmit(channel, payload);
   ```
5. **Standalone Preview Fallback:** Outside WebView2 (during `pnpm dev` or Vitest), `aetherClient.ts` transparently provides an in-memory `createPreviewFallbackAPI()`.

### 3.2 Canonical IPC Channel Domains (`src/shared/ipc.ts`)
| Namespace | Canonical Channels |
| :--- | :--- |
| `app:*` / `window:*` | `app:get-snapshot`, `window:start-drag`, `window:minimize`, `window:maximize-toggle`, `window:close`, `window:fullscreen-toggle`, `window:set-insets`, `window:set-overlay-visible` |
| `tab:*` / `tabs:*` | `tab:create`, `tab:close`, `tab:activate`, `tab:reopen-closed`, `tabs:get-closed`, `tab:duplicate`, `tab:pin-toggle`, `tab:mute-toggle`, `tab:reorder`, `tab:navigate`, `tab:go-back`, `tab:go-forward`, `tab:reload`, `tab:stop`, `tab:set-zoom`, `tab:hibernate`, `tab:wake`, `tab:hibernate-inactive`, `tab:find-in-page`, `tab:stop-find`, `tab:toggle-devtools`, `tab:capture-screenshot`, `screenshot:capture`, `tab:print`, `tab:save-pdf`, `tab:get-reader-content`, `tab:set-group`, `tab:move-to-workspace`, `tab:pip`, `tab:translate-in-place`, `tab:translate-restore`, `translate:text`, `tab:context-action`, `tab:apply-boost`, `tab:copy-clean-url`, `tab:view-source` |
| `group:*` / `workspace:*` / `split:*` | `group:create/update/delete`, `workspace:create/switch/update/delete`, `split:enable/disable/set-ratio/swap/set-active-pane` |
| `perf:*` | `perf:get-metrics`, `perf:set-eco-mode`, `perf:update-eco-policy`, `perf:update-limiter`, `perf:trim-memory`, `perf:kill-tab` |
| `security:*` / `shield:*` / `privacy:*` | `security:get-shield-config`, `security:update-shield-config`, `security:set-site-override`, `security:toggle-whitelist`, `security:get-shield-stats`, `security:reset-shield-stats`, `security:get-site-info`, `security:get-permissions`, `security:set-permission`, `security:clear-permissions`, `privacy:clear-browsing-data`, `security:panic-burn`, `security:get-audit`, `shield:get-filter-lists`, `shield:update-filter-lists` |
| `vault:*` | `vault:get-status`, `vault:setup`, `vault:unlock`, `vault:lock`, `vault:list`, `vault:get`, `vault:save`, `vault:delete`, `vault:generate-password`, `vault:totp`, `vault:health` |
| `bookmarks:*` / `history:*` / `downloads:*` / `settings:*` | Persistent storage CRUD, Netscape HTML import/export, SHA-256 download controls, live `settings:update` |
| `boosts:*` / `reading-list:*` / `notes:*` / `sessions:*` | Per-site `SiteBoostConfig` persistence, Reading List, Quick Notes, Named Sessions, and `session:restore-crash` |
| `importer:*` / `media:*` / `ai:*` | `importer:detect`, `importer:run`, `media:list`, `media:control`, `ai:chat`, `ai:summarize-tab` |

### 3.3 Split React Context Architecture (`useBrowserStore.tsx`)
To prevent high-frequency telemetry ticks or hover status-bar updates from re-rendering the entire tab strip or settings tree, renderer state is split into four independent React contexts:
- **`SettingsContext` (`useSettings()`):** Low-frequency `settings`, `accentId`, `boosts`, and `api`.
- **`TelemetryContext` (`useTelemetry()`):** High-frequency `metrics`, `shieldStats`, `recentBlocked`, `statusBarText`, `focusTimer`, and `toasts`.
- **`OverlayContext` (`useOverlay()`):** Popover/modal state with a **ref-counted** WebView2 overlay stack (`pushModalOverlay` / `popModalOverlay`) so overlapping modals never prematurely reveal child WebView2 surfaces.
- **`TabsContext` (`useTabs()`):** `tabs`, `tabGroups`, `workspaces`, `splitView`, `windowState`, `activeSiteSecurity`, `downloads`, `bookmarks`, `findResult`, `translateStates`, and `uncleanShutdown`.

---

## 4. Data Persistence Schemas

All persistent state is stored under `%APPDATA%\AetherBrowser\` by `crates/aether-core/src/storage.rs` using a **250 ms debounced background writer thread** (`aether-storage-writer`) with **atomic write-then-rename** (`*.tmp` → `std::fs::rename`) and synchronous `flush()` on clean shutdown. All JSON keys use `#[serde(rename_all = "camelCase")]`.

| File | Owner Crate | Format / Encryption |
| :--- | :--- | :--- |
| `settings.json` | `aether-core` | Plaintext JSON (`BrowserSettings`, incl. embedded `eco`, `shield`, `resourceLimiter`, `ntpWidgets`, `sidebarApps`, AI config) |
| `workspaces.json` | `aether-core` | Plaintext JSON (`Workspace[]`: Personal, Work, Research, Private + user containers) |
| `groups.json` | `aether-core` | Plaintext JSON (`TabGroup[]`) |
| `session.json` | `aether-core` | Plaintext JSON (`SessionData` with `closedTabs`, excludes Private workspaces) |
| `session.active` | `aether-core` | Crash-recovery sentinel file created on startup and deleted on clean exit |
| `session-snapshots.json` | `aether-core` | Plaintext JSON (`SessionSnapshot[]` user-saved sessions) |
| `bookmarks.json` | `aether-core` | Plaintext JSON (`Bookmark[]`, plus Netscape HTML import/export) |
| `history.json` | `aether-core` | Plaintext JSON (`HistoryEntry[]`, capped at 5,000, O(1) move-to-front, excludes Private) |
| `permissions.json` | `aether-core` | Plaintext JSON (`SitePermissionEntry[]` per-origin allow/deny/ask decisions) |
| `downloads.json` | `aether-core` | Plaintext JSON (`DownloadItem[]` with SHA-256 digests and danger metadata) |
| `boosts.json` | `aether-core` | Plaintext JSON (`Record<host, SiteBoostConfig>` with compiled CSS snapshot) |
| `reading-list.json` | `aether-core` | Plaintext JSON (`ReadingListItem[]`) |
| `notes.json` | `aether-core` | Plaintext JSON string (Quick Notes) |
| `vault.enc.json` | `aether-vault` | **AES-256-GCM Encrypted (v2)** — Base64 `kdf.salt`, `verifier.{iv,ciphertext}`, per-entry `encrypted.{iv,ciphertext}` with AAD, and whole-vault HMAC-SHA256 `mac` |
| `filter_lists/` & snapshot cache | `aether-shield` | Downloaded EasyList/EasyPrivacy/uBlock/AdGuard TR/Peter Lowe lists + `< 5 ms` serialized `adblock-rust` binary snapshot cache |
| `profiles/<partition>/` | `aether-app` | Dedicated WebView2 user-data directories per non-private workspace container |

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

#### Deterministic Bounds Calculation (`crates/aether-core/src/layout.rs`)
The Chrome UI reports content insets `{ top, bottom, left, right }` via `window:set-insets`. When any popover, dropdown, context menu, or modal opens, the ref-counted `OverlayContext` calls `window:set-overlay-visible(true)` to hide child `WebView2` surfaces cleanly behind the Chrome UI overlay layer (except inline `FindBar`, which lives inside top chrome insets so the live webpage stays visible).
- **Single Pane:** Active child `WebView2` receives `{ x, y, width, height }`.
- **Split View (`divider = 4px`):**
  - `left_w = floor((width - 4) * clamp(ratio, 0.20, 0.80))`
  - `right_w = width - 4 - left_w`
  - Left `WebView2`: `{ x, y, width: left_w, height }`
  - Right `WebView2`: `{ x: x + left_w + 4, y, width: right_w, height }`
