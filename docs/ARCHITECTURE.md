# Aether Browser v2 — System Architecture

**Version:** 2.0 (Native Rust + System WebView2 + `adblock-rust`)  
**Host Stack:** Rust (`tao` · `wry` · `webview2-com` · `windows` · `adblock` · `aes-gcm` · `scrypt` · `zeroize` · `sysinfo` · `rust-embed`)  
**Chrome UI Stack:** React 19 · TypeScript · Vite · Tailwind CSS (embedded into `aether-browser.exe` via `aether://`)  
**Platform:** Windows 10 / 11 (x64)

---

## 1. Multi-Process Native Rust + WebView2 Architecture

Aether Browser v2 replaces Electron's heavy Node.js + bundled Chromium shell with a **single ~10–15 MB native Rust executable (`aether-browser.exe`)** orchestrating OS-native **Microsoft Edge WebView2** instances via `tao`, `wry`, and `webview2-com`.

```mermaid
flowchart TB
    subgraph OS["Windows 10 / 11 OS Process Space"]
        subgraph RustHost["Native Rust Host Process (aether-browser.exe — ~10-15 MB)"]
            APP["crates/aether-app<br/>tao Frameless Window & Event Loop"]
            CORE["crates/aether-core<br/>Models, Hibernation, Layout, Omnibox, Storage, sysinfo"]
            SHIELD["crates/aether-shield<br/>adblock-rust (EasyList/uBlock) + Cosmetic + Anti-FP"]
            VAULT["crates/aether-vault<br/>AES-256-GCM + scrypt + zeroize"]
            EMBED["rust-embed<br/>Serves out/renderer/ over aether://"]
            RPC["wry IPC JSON-RPC Router<br/>window.ipc.postMessage -> dispatch"]
        end

        subgraph ChromeWV["Chrome UI WebView2 (Privileged aether:// Origin)"]
            REACT["React + Tailwind Zero-GPU UI<br/>Tabs, Omnibox, Sidebar, Modals"]
            CLIENT["aetherClient.ts<br/>JSON-RPC Bridge (window.ipc)"]
            REACT <--> CLIENT
        end

        subgraph TabWVs["Isolated Child WebView2 Tab Processes (OS AppContainer Sandbox)"]
            T1["Tab 1 (Active)<br/>Full WebView2 + add_WebResourceRequested"]
            T2["Tab 2 (Split Right)<br/>Independent Bounds via set_bounds()"]
            T3["Tab 3 (Background Suspended)<br/>ICoreWebView2_3::TrySuspend() — 0% CPU/GPU"]
            T4["Tab 4 (Hibernated)<br/>DESTROYED — 0 MB Renderer RAM"]
        end
    end

    EMBED -->|"aether://index.html"| ChromeWV
    CLIENT <-->|"JSON-RPC postMessage / __aetherResolve / __aetherEmit"| RPC
    RPC --> CORE
    RPC --> SHIELD
    RPC --> VAULT
    APP -->|"Bounds, Lifecycle, Nav"| T1
    APP -->|"Bounds, Lifecycle, Nav"| T2
    APP -->|"TrySuspend() / Resume()"| T3
    CORE -.->|"Destroy / Restore"| T4
    SHIELD -->|"add_WebResourceRequested (204 block)<br/>AddScriptToExecuteOnDocumentCreated"| TabWVs
```

### Why Native Rust + WebView2?
1. **No Bundled Chromium / No Node.js:** Windows 10/11 ships with the evergreen Edge WebView2 runtime shared at the OS level, cutting RAM usage by **60%–75%** and shrinking the Aether binary from ~200 MB to **~10–15 MB**.
2. **True OS-Level Background Suspension:** Unlike Electron (which only offers Chromium timer throttling), `webview2-com` exposes `ICoreWebView2_3::TrySuspend()`, instructing Windows to freeze hidden background tabs at **0% CPU and 0% GPU** with sub-25 ms resume.
3. **Real Network + Cosmetic Ad Blocking in Rust:** `ICoreWebView2::add_WebResourceRequested` intercepts every resource request in native Rust and evaluates it against Brave's **`adblock-rust`** engine (EasyList, EasyPrivacy, uBlock, cryptominers) in `< 0.1 ms`, returning an empty `204` response *before* any network bytes are fetched.

---

## 2. Cargo Workspace & Repository Structure

```text
browsers/
├── Cargo.toml                          # Rust Cargo workspace root
├── crates/
│   ├── aether-core/                    # Shared pure-Rust browser engine logic
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── models.rs               # CamelCase Serde models matching src/shared/types.ts
│   │       ├── hibernation.rs          # HibernationEngine, eligibility & Eco profiles
│   │       ├── layout.rs               # compute_split_bounds() single & dual pane geometry
│   │       ├── omnibox.rs              # URL/domain/bangs (!g,!gh,!yt,!w,!ddg,!mdn,!npm) + safe calc
│   │       ├── storage.rs              # Atomic JSON persistence in %APPDATA%/AetherBrowser
│   │       └── telemetry.rs            # OS-level CPU/RAM/process metrics via sysinfo
│   ├── aether-shield/                  # Ad/Tracker/Cryptominer & Privacy Shield
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs                  # ShieldEngine facade, stats & config
│   │       ├── adblock.rs              # Brave adblock-rust (EasyList/EasyPrivacy/uBlock)
│   │       ├── cosmetic.rs             # Cosmetic CSS element hiding & YouTube ad cleaner
│   │       └── privacy.rs              # HTTPS-Only, tracking param stripping, Anti-FP script
│   ├── aether-vault/                   # Pure-Rust Encrypted Password Vault
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs                  # Vault manager, unlock/lock, CRUD, CSPRNG generator
│   │       └── crypto.rs               # AES-256-GCM + scrypt KDF + zeroize key wiping
│   └── aether-app/                     # Native Windows executable (aether-browser.exe)
│       ├── Cargo.toml
│       └── src/
│           ├── main.rs                 # tao window, wry Chrome UI, aether:// rust-embed
│           ├── webview_manager.rs      # Child WebView2 lifecycle, Split View, TrySuspend()
│           ├── resource_interceptor.rs # ICoreWebView2::add_WebResourceRequested -> aether-shield
│           └── ipc.rs                  # JSON-RPC dispatcher (window.ipc -> core/shield/vault)
├── src/
│   ├── shared/                         # Canonical TypeScript types, IPC constants & defaults
│   ├── renderer/                       # React + Vite + Tailwind Zero-GPU Chrome UI
│   │   └── src/services/aetherClient.ts # Unified transport: window.aether | window.ipc | preview
│   ├── main/                           # Legacy v1 Electron host (retained for reference/tests)
│   └── preload/                        # Legacy v1 Electron preload
├── tests/                              # Vitest test suite for frontend & shared contracts
├── docs/                               # PRD, Architecture, Security, Performance specs
├── package.json
└── README.md
```

---

## 3. Canonical JSON-RPC IPC Contract & Security Boundaries

Aether v2 preserves the exact `IPC_INVOKE` and `IPC_EVENTS` channel strings from `src/shared/ipc.ts` so the React Chrome UI works identically across Native Rust (`window.ipc`) and legacy Electron (`window.aether`).

### 3.1 Native Rust ↔ Chrome UI Transport
1. **Request (Renderer → Rust):**
   `aetherClient.ts` generates a unique request `id` and invokes:
   ```ts
   window.ipc.postMessage(JSON.stringify({ id, channel, args }));
   ```
2. **Dispatch (Rust `wry` `ipc_handler`):**
   - Strictly attached **only** to the Chrome UI WebView (`aether://localhost/index.html`). Untrusted web tabs **never** have an `ipc_handler` bound and cannot send messages to the Rust host.
   - Dispatches `channel` to `aether-core`, `aether-shield`, or `aether-vault`.
3. **Response (Rust → Renderer):**
   Rust calls `chrome_webview.evaluate_script(...)` to invoke:
   ```ts
   window.__aetherResolve(id, ok, payload);
   ```
4. **Push Events (Rust → Renderer):**
   Live state updates (tabs, shield block counts, `sysinfo` metrics, downloads, find results) are pushed via:
   ```ts
   window.__aetherEmit(channel, payload);
   ```

### 3.2 IPC Channel Domains
| Namespace | Core Operations |
| :--- | :--- |
| `window:*` | `minimize`, `maximize`, `close`, `setInsets`, `setOverlayVisible` |
| `tabs:*` | `create`, `close`, `activate`, `reopenClosed`, `duplicate`, `pin`, `mute`, `navigate`, `goBack`, `goForward`, `reload`, `stop`, `zoom`, `toggleDevTools`, `hibernate`, `wake`, `findInPage` |
| `groups:*` / `workspaces:*` / `split:*` | Tab group CRUD, workspace switching, Split View enable/disable/ratio/swap |
| `perf:*` | `getMetrics` (`sysinfo`), `setEcoMode`, `updateEcoConfig`, `hibernateAllInactive`, `killTabProcess` |
| `security:*` | `getConfig`, `updateConfig`, `getStats`, `toggleSiteWhitelist`, `addCustomRule`, `getSiteInfo`, `clearBrowsingData` |
| `vault:*` | `getState`, `setup`, `unlock`, `lock`, `listEntries`, `addEntry`, `updateEntry`, `deleteEntry`, `generatePassword` |
| `bookmarks:*` / `history:*` / `downloads:*` / `settings:*` | Persistent storage CRUD, HTML bookmark import/export, SHA-256 download verification |

---

## 4. Data Persistence Schemas

All persistent data is stored in `%APPDATA%\AetherBrowser\` by `crates/aether-core/src/storage.rs` and `crates/aether-vault` using **atomic write-then-rename** (`file.json.tmp` → `std::fs::rename`). All structs use `#[serde(rename_all = "camelCase")]`.

| File | Owner Crate | Format / Encryption |
| :--- | :--- | :--- |
| `settings.json` | `aether-core` | Plaintext JSON (`BrowserSettings`) |
| `workspaces.json` | `aether-core` | Plaintext JSON (`Workspace[]`) |
| `sessions.json` | `aether-core` | Plaintext JSON (`PersistedSession`, excludes Private workspaces) |
| `bookmarks.json` | `aether-core` | Plaintext JSON (`Bookmark[]`, plus Netscape HTML import/export) |
| `history.json` | `aether-core` | Plaintext JSON (`HistoryEntry[]`, capped & LRU pruned, excludes Private) |
| `shield-config.json` | `aether-shield` | Plaintext JSON (`ShieldConfig`, custom rules, allowlisted origins) |
| `vault.enc.json` | `aether-vault` | **AES-256-GCM Encrypted** (`saltHex`, `ivHex`, `ciphertextHex` with GCM tag) |

---

## 5. Core State Machines

### 5.1 Two-Tier Tab Suspension & Hibernation Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Active: Tab Created / Focused

    Active --> BackgroundLive: Another Tab Focused
    BackgroundLive --> Active: User Clicks Tab

    BackgroundLive --> Suspended: Idle > Suspend Delay\nICoreWebView2_3::TrySuspend()\n(0% CPU, 0% GPU, DOM Kept)
    Suspended --> Active: User Clicks Tab\nICoreWebView2_3::Resume() (<25ms)

    Suspended --> Hibernated: Idle > Hibernate Threshold AND Eligible\n(Not Pinned, Not Audible, Not in SplitView)
    BackgroundLive --> Hibernated: Manual Hibernate Command

    note right of Hibernated
        Child WebView2 completely destroyed.
        0 MB renderer RAM, 0 OS PIDs.
        Metadata (~2 KB Rust struct) retained.
    end note

    Hibernated --> Restoring: User Clicks Tab
    Restoring --> Active: New Child WebView2 Created &\nNavigated to Preserved URL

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
The Chrome UI reports content insets `{ top, bottom, left, right }` via `window:setInsets`. When a modal/popover opens, `window:setOverlayVisible(true)` temporarily hides child `WebView2` surfaces so HTML overlays render cleanly on top.
- **Single Pane:** Active child `WebView2` receives full content rect `{ x, y, width, height }`.
- **Split View (`divider = 4px`):**
  - `left_w = floor((width - 4) * clamp(ratio, 0.20, 0.80))`
  - `right_w = width - 4 - left_w`
  - Left `WebView2`: `{ x, y, width: left_w, height }`
  - Right `WebView2`: `{ x: x + left_w + 4, y, width: right_w, height }`
