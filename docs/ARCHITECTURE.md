# Aether Browser — System Architecture

**Version:** 4.6.2  
**Host Stack:** Rust (`stable-x86_64-pc-windows-msvc` · `tao` · `http = "1"` · `webview2-com` · `windows` · `aether-shell-native` · `adblock` · `aes-gcm` · `scrypt` · `x25519-dalek` · `zeroize` · `ed25519-dalek` · `p256` · `rsa` [optional `extensions-pkg`] · `arti-client 0.49` · `sysinfo` · `rust-embed`)  
**Chrome UI Stack:** Isolated 3-Environment WebView2 (`SharedTabEnvManager`: dedicated `chrome_env` + shared `direct_env` + lazy `tunneled_env`) — React 19 · TypeScript · Pure Vite 6 · Tailwind CSS (`out/renderer/` embedded via `rust-embed`, served exclusively on `aether-chrome://localhost` inside `chrome_env`, Win11 22H2+ DWM Mica)  
**Primary Platform:** Windows 10 / 11 (`x64`); Linux (`aether-platform-linux`) and CEF (`aether-engine-cef`) are experimental/in-development; `aether-chrome-gpui` (edition 2024) is standalone/excluded from the default Cargo workspace

---

## 1. Multi-Process Native Rust + 3-Environment WebView2 Architecture

Aether Browser compiles to a native Rust host executable (`target/release/aether-browser.exe`, built on `tao` + `http = "1"` + `webview2-com`, with an embedded Win32 `PerMonitorV2` + Windows 10/11 `<supportedOS>` manifest) with **zero Electron and zero Node.js**. UI chrome is rendered by React 19 + TypeScript + Vite 6 + Tailwind inside `chrome_webview`, hosted in a **dedicated, isolated `chrome_env`** inside `SharedTabEnvManager` (`<data_root>/chrome-ui`, `SetProfileName("aether-chrome")`, extensions disabled, `aether-chrome://` scheme registered exclusively here). User web tabs run in a separate shared **`direct_env`** (`--enable-quic`) or a **lazy `tunneled_env`** instantiated only when DPI-bypass/Tor/custom-proxy lanes are active. **`aether-shell-native`** is a lean Win32 frame & layout crate providing DWM Mica/Acrylic (gated to Windows 11 22H2 build `>= 22621`), Rounded Corners, `WM_NCHITTEST` / Snap Layouts, theme tokens, and multi-pane split bounds.

```mermaid
flowchart TB
    subgraph OS["Windows 10 / 11 OS Process Space"]
        subgraph RustHost["Native Rust Host Process (aether-browser.exe · PerMonitorV2 Manifest)"]
            MAIN["crates/aether-app/src/main.rs & app_runtime/<br/>tao Event Loop, --profile/--app/--pwa/--workspace, Condvar Ticker"]
            BROWSER["crates/aether-app/src/browser/<br/>SharedTabEnvManager, SidebarAppWebView, CRX2/CRX3 Extensions,<br/>PWA Launcher (.lnk), EcoQoS/Suspension, Telemetry, IPC Router"]
            HOOKS["crates/aether-app/src/webview2_hooks/<br/>4-Layer Chrome Isolation, Shield + CNAME DoH Worker, BounceTracker,<br/>Closed Shadow-DOM Autofill, CapturePreview, F12 DevTools, Cutouts, AX Tree"]
            MCPBRIDGE["crates/aether-app/src/mcp_bridge.rs<br/>Local Named Pipe (aether-mcp-{sid_hex}-{hash_hex}) + CSPRNG Bearer Token"]
            CORE["crates/aether-core<br/>models/, storage/, secrets.rs (DPAPI+DACLs), sync/ (v1+v2 Relay/BYOC/BYOS),<br/>hibernation, importer, layout, net/SSRF, omnibox, DXGI/PDH telemetry"]
            SHIELD["crates/aether-shield<br/>2 adblock::Engine (content + malware) + tracker/annoyance hashes,<br/>CNAME Uncloaking, BounceTracker, Surrogates, Built-in Scriptlets, Updater"]
            TUNNEL["crates/aether-tunnel<br/>Lazy 0-thread TunnelManager, DohConnPool, Fast-DPI SNI Split,<br/>Arti Tor 0.49 (default `tor`), WorkspaceLaneRouter, SSRF Defense"]
            VAULT["crates/aether-vault<br/>Vault v4: Passwords, TOTP, Cards, Addresses, Passkeys (ES256/EdDSA),<br/>SSH Keys (Ed25519/P-256), Workspace API/Env Secrets"]
            PILOT["crates/aether-pilot<br/>PilotSlot (Pure/Assist/Pilot), 4-Layer Firewall, agent_loop, skills,<br/>Expeditions/WorkCanvas, HybridRagIndex, UnifiedActionPolicy, BoundedScheduler"]
            SHELL["crates/aether-shell-native<br/>Win32 DWM Mica/Acrylic/Corners, WM_NCHITTEST / Snap Layouts,<br/>Theme Tokens & Multi-Pane Split Bounds"]
            EMBED["crates/aether-app/src/assets.rs<br/>rust-embed out/renderer/ over aether-chrome://localhost + Strict CSP<br/>256-entry Favicon LRU + 24-entry/6 MB Thumb LRU"]
        end

        subgraph ChromeEnv["SharedTabEnvManager chrome_env (Isolated UDF: chrome-ui · Extensions Disabled)"]
            subgraph ChromeWV["chrome_webview (SetProfileName('aether-chrome') · aether-chrome://localhost ONLY)"]
                REACT["React 19 + Vite 6 + Tailwind (8 locales)<br/>Split Contexts + Docked Sidebar + SpaceRoute Prompt + GlanceOverlay"]
                CLIENT["nativeTransport / aetherClient.ts<br/>window.ipc JSON-RPC Bridge"]
                REACT <--> CLIENT
            end
        end

        subgraph DirectEnv["SharedTabEnvManager direct_env (Primary UDF · --enable-quic · MV3 Extensions)"]
            TABS["Workspace Web Tabs (SetProfileName per workspace / Default)<br/>Private Tabs (SetIsInPrivateModeEnabled) · TrySuspend + EcoQoS"]
            HIB["Hibernated Tabs (DESTROYED — 0 MB Renderer RAM)"]
            SIDEBAR["Docked Right SidebarAppWebView (260..=640 px) + Native Glance WebView2"]
        end

        TUNENV["Lazy tunneled_env (Shared Primary UDF w/ tunneled Fallback · Created Only When Tunnel/Lane Active)"]
        CLI["aether-cli (`aether mcp-serve`)<br/>9 MCP Tools (Live Pipe or Offline --state)"]
    end

    EMBED -->|"aether-chrome://localhost (chrome_env ONLY)"| ChromeWV
    CLIENT <-->|"JSON-RPC postMessage / __aetherResolve / __aetherEmit"| BROWSER
    CLI <-->|"Named Pipe + mcp-bridge.json Bearer Token"| MCPBRIDGE
    MCPBRIDGE --> MAIN
    MAIN --> BROWSER
    BROWSER --> CORE
    BROWSER --> SHIELD
    BROWSER --> TUNNEL
    BROWSER --> VAULT
    BROWSER --> PILOT
    BROWSER -.->|"WM_NCHITTEST / DWM Policy / Split Bounds"| SHELL
    HOOKS --> ChromeEnv
    HOOKS --> DirectEnv
    HOOKS -->|"Tunnel / Workspace Lane Active"| TUNENV
```

### Core Architectural Pillars
1. **3-Environment `SharedTabEnvManager` (`chrome_env` / `direct_env` / lazy `tunneled_env`) & Lean `aether-shell-native`:**
   - **`chrome_env` (Privileged Chrome UI Process Isolation):** Dedicated UserDataFolder (`<data_root>/chrome-ui`), `SetProfileName("aether-chrome")`, `enable_browser_extensions = false`, `SetIsReputationCheckingRequired(false)`, and exclusive registration of the `aether-chrome://` custom scheme. Isolating `chrome_webview` in its own WebView2 environment provides three concrete guarantees:
     1. **Security & Extension Isolation:** Untrusted web content and MV3 browser extensions in `direct_env`/`tunneled_env` never share a Chromium browser process, profile store, or custom-scheme registration with the privileged `window.ipc` chrome UI.
     2. **Lock-Free Direct ↔ Tunneled Switching:** Because `chrome_webview` never holds a lock on `primary_user_data_dir`, toggling DPI-bypass/Tor modes can shut down `direct_env` and spin up `tunneled_env` on the same shared cookie jar without restarting or tearing down the UI shell.
     3. **Crash Containment:** `rebuild_chrome_webview_on_crash` can invalidate and rebuild `chrome_env` cleanly without disturbing live web tabs in `direct_env`/`tunneled_env` (and tab environment exits never take down the shell).
   - **`direct_env` & Lazy `tunneled_env` (Web Content):** `direct_env` hosts regular workspace tabs (`--enable-quic`, per-workspace `SetProfileName("ws-<id>")` or native `Default` for `ws-default`), private tabs (`ws-private` + `SetIsInPrivateModeEnabled(true)`), `SidebarAppWebView`, and native Glance WebView2 inside `primary_user_data_dir`. `tunneled_env` (`--proxy-server=http://127.0.0.1:<port>`, `--disable-quic`) is instantiated lazily only when a tunnel or workspace lane is active, sharing `primary_user_data_dir` (with deterministic port-free `<data_root>/tunneled` fallback during live multi-window switches).
   - **4-Layer Chrome Isolation:** `aether-chrome://*` custom-scheme registration (`chrome_env` only) + resource filtering, `FrameNavigationStarting` allow-list guards (both `chrome_webview` and web tabs), `NewWindowRequested`, `expose_window_ipc`, and `add_WebMessageReceived` (`should_dispatch_chrome_ipc`) attach exclusively to `chrome_webview`. Web tabs are blocked from navigating or requesting `aether-chrome:` / `aether-chrome.localhost` (`403 Forbidden`). Release builds remove `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` at startup (`main.rs`) and pass `--force-webrtc-ip-handling-policy=disable_non_proxied_udp`.
   - `aether-shell-native` handles Win32 DWM Mica/Acrylic (gated to Windows 11 22H2 build `>= 22621`) and Rounded Corners (`Win32DwmCompositor`, `DwmWindowPolicy`), `WM_NCHITTEST` / `HTMAXBUTTON` Snap Layouts, theme tokens, and multi-pane split bounds (`compute_split_bounds_n`).
2. **2-Engine `aether-shield`, CNAME Uncloaking & `BounceTracker`:**
   - Compiles **2** `adblock::Engine` instances (`content_engine` + `malware_engine`) alongside **`tracker_rule_hashes`** and **`annoyance_rule_hashes`** for per-category toggling without duplicating full engines.
   - **CNAME Uncloaking (`resource_filter.rs`, `cname.rs`):** Bounded TTL `CnameCache` (`2,048` entries, `300 s` TTL / `60 s` error backoff) + `CloakedCookieHostSet` + non-blocking `"aether-cname-doh"` DoH worker (`sync_channel(256)` via `try_send`, Cloudflare/Google JSON & RFC 8484 wire format). Synchronously evaluates chains via `shield.evaluate_cname_chain(...)`, returning `204` on block and stripping outgoing `Cookie` headers on cloaked cookie hosts (note: WebView2 COM response headers are read-only for `Set-Cookie`).
   - **Bounce-Tracking Defense (`bounce.rs`, `navigation_gate/`):** Records tab redirect hops with `IsUserInitiated()` gesture flags, identifies automated `< 2000 ms` bounce chains, and purges due origins via `BrowserEngine::purge_due_bounce_origins` (`clear_origin_storage_cdp` or pending origin burns), triggered on `UserEvent::TabNavigated` and explicit IPC commands; prunes tab state on close.
   - **Live Filter Updater:** SSRF-safe HTTPS (`15 MiB` cap, 5-hop redirect checks, ETag/304) including **AdGuard Turkish** and core community lists; remote/custom lists are stripped of `TRUSTED_SCRIPTLET_PERMISSION`.
3. **Lazy `aether-tunnel` + Per-Workspace `WorkspaceLaneRouter`:**
   - Zero background threads when `TunnelMode::Off` via `TunnelManager::start_lazy_off_with_preferred_port`.
   - `arti-client 0.49` (default feature `tor`) powers embedded Arti Tor with bridges, exit country, circuit rotation, Ephemeral Private Tor, and `.onion` v3 strictly gated to `TunnelMode::Tor`.
   - **`WorkspaceLaneRouter`** is shared inside `ProxySharedState`, extracting `ws-<id>` from the single `Proxy-Authorization` header to enforce per-workspace policies (`direct`, `doh3-only`, `dpi-ech-bypass`, `tor`, `custom-proxy`; `wire-guard` is unimplemented and rejected by `validate_workspace_route_mode`), custom upstream proxies, and composite **`(workspace_id, etld1)`** Tor isolation keys (`composite_isolation_key`, honoring per-workspace `tor_exit_country` overrides).
4. **Vault v4 & Windows Hello v2:**
   - `aether-vault` (`VAULT_VERSION_V4`) extends encrypted storage beyond passwords/TOTP/cards/addresses to **Passkeys** (`ES256`/`EdDSA`), **SSH Keys** (`Ed25519`/`P-256` generate/import/sign), and **Workspace API/Env Secrets** (`.env` export), all encrypted with per-entry AES-256-GCM + domain-separated AAD, `scrypt` (`log_n = 17` prod / `12` test), whole-vault HMAC-SHA256, and `zeroize`.
   - `vault_hello.rs` wraps unlock payloads using TPM-CNG (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP) with DPAPI fallback and CredUI `EqualSid` verification. `vault.devicekey.json` v2 authenticates `require_verify_on_reveal` and `require_hardware_hello` inside the DPAPI-sealed payload and enforces `requireVerifyOnReveal` across `vault:get`, `vault:totp`, `vault:get-card`, `vault:ssh-sign`, `vault:api-secrets-get`, `vault:api-secrets-export-env`, and `vault:autofill-inline` (`kind == "card"`).
5. **Multi-Tier E2EE Sync (`crates/aether-core/src/sync/`, `aether-sync-server`, `workers/sync-relay`):**
   - Local `.aethersync` bundles, **Tier 1 Sync v2 Relay** (`SyncRelayV2Client` speaking the wire protocol of `aether-sync-server` and Cloudflare Workers + R2/D1 `workers/sync-relay` with **ephemeral X25519 DH + client-only 80-bit `pairing_secret`** pairing authenticated via opaque `roomToken` / `X-Pairing-Token`, paginated delta push/pull, safe `X-Compacted-Through-Seq` checkpoint ETag CAS, and broadcast-preserving Send-Tab inbox), **Tier 2 BYOC** (`ByocFsTransport` folder + **`ByocWebDavTransport`** with DPAPI-sealed auth), and **Tier 3 BYOS HTTPS** (`ETag`/`If-Match` + SSRF DNS pinning). `sync_v2_byoc.json` is sealed with DPAPI (`AETHERSYNCBYOC1:`) and wiped with `sync.state.json` and `sync_tier.json` on `sync:disconnect` and Panic Burn (`wipe_sync_state`).
6. **Dual-Posture `PilotSlot`, Faz 1–4 AI Stack & Live Named Pipe MCP Bridge:**
   - `PilotSlot` guarantees zero heap allocation, zero background threads, zero pipes/sockets, zero RAG memory, and zero mic handles in `Pure`; `AppRuntime::sync_mcp_bridge_for_posture` starts `mcp_bridge` only in `Assist`/`Pilot`, and downgrade to `Pure` cancels work expeditions, stops scheduled tasks, clears `HybridRagIndex`, calls `shutdown_voice_on_pure()`, resets `taint_tracker`, disables `AI_CONTEXT_MENU_ENABLED`, and tears down the bridge.
   - **Faz 1–4 Modules:** Multi-tab spotlighted DOM + `MemoryStore` + `ai:rewrite-selection` + Omnibox `@ai` / `/ai` + native context menu AI actions (Faz 1); multi-provider native tool-calling ReAct loop (`agent_loop.rs`, `pilot_runner.rs`) with live `build_verify_handle_script` TOCTOU (Faz 2); isolated `Aether Work` (`expeditions.rs`, `work_orchestrator.rs`, `aether://work`), declarative `skills.rs`, and zero-disk-write CDP viewport multimodal vision (`cdp/capture.rs`, Layer-2 local-only gated) (Faz 3); offline `HybridRagIndex` (BM25 + 64-dim `i8` vectors + RRF, `rag.rs` / `rag_manager.rs`), opt-in local Whisper (`voice_local.rs`, zero cloud audio upload), `UnifiedActionPolicy` (`policy.rs`), and `BoundedScheduler` (`scheduler.rs` / `task_scheduler.rs`, headless Tier 2/3 auto-pause to `PausedForCheckpoint`) (Faz 4).
   - `mcp_bridge.rs` exposes a local Named Pipe (`\\.\pipe\aether-mcp-{sid_hex}-{hash_hex}`, user-only DACL, `PIPE_REJECT_REMOTE_CLIENTS`) / Unix socket authenticated by a 256-bit CSPRNG bearer token written atomically to owner-only `<data_dir>/mcp-bridge.json`. Dispatches `UserEvent::McpBridgeRequest` to `BrowserEngine::handle_mcp_bridge_command(...)` covering **9 MCP tools** with `UnifiedActionPolicy` / `ExternalAgentPolicy`, `CheckpointAuthority`, and `dom_node_hash` TOCTOU enforcement.
7. **Workspace Hardening, PWA Launcher & Extensions:**
   - Strict fail-closed biometric workspace unlock (`bypassForTest` gated behind `#[cfg(test)]` only; Vault master-password fallback when OS Hello is unavailable), validated `externalAgentPolicy` per-workspace CRUD, `SpaceRouteBehavior::Ask` floating confirmation prompt, and Windows Start Menu `.lnk` PWA shortcuts (`pwa_launcher.rs`) + `--app`/`--pwa`/`--workspace` standalone launch.
   - Extensions unpack via shared **`aether_core::extensions_pkg`** (optional `extensions-pkg` feature on `aether-core`, zip-slip-safe extractor with `64 MB` / `2,048` file caps) and verify **CRX2/CRX3 cryptographic signatures** (`RSA-SHA256`, `ECDSA P-256`, `Ed25519`, multi-proof `any()` match on `SignedData.crx_id`, strict RFC 5480 P-256 parsing) before WebView2 `AddBrowserExtension` registration.
   - Live Folders (`browser/live_folders.rs`, `folders:refresh-live`) and PWA manifest inspection (`pwa:inspect-manifest` in `ipc_v4/boost_pwa_mods.rs`) perform deferred SSRF-safe HTTPS fetches with DNS pinning (`redirects(0)`, byte caps, XML entity/DOCTYPE rejection).

---

## 2. Cargo Workspace Layout (14 Active Crates + 1 Excluded)

```text
aether-browser/
├── Cargo.toml                                # Workspace root (v4.6.2, 14 members + 1 excluded)
├── LICENSE                                   # MIT License
├── vite.config.ts                            # Pure Vite 6 build -> out/renderer/
├── crates/
│   ├── aether-core/                          # models/, storage/, crypto_util.rs, secrets.rs, sync/ (mod, byos, crypto, delta_v2, merge, persistence, reconcile, relay_v2, sanitize, types), hibernation, importer, layout, net, omnibox, telemetry
│   ├── aether-shield/                        # lib, engine, matching, bounce, cname, cosmetic, threat, url_utils, scriptlets/, snapshot/, updater/ (incl. AdGuard Turkish)
│   ├── aether-vault/                         # Vault v4: lib, auth, cards_addresses, crypto/, dev_secrets, dev_secrets_store, entries, lockout, passkeys, passkeys_store, totp
│   ├── aether-tunnel/                        # lib, proxy/, doh, dpi, tor/bridges/ (discovery, mod, parse, pt_verify), upstream, security, WorkspaceLaneRouter
│   ├── aether-app/                           # Primary Windows host (`aether-browser.exe`, features: `default`, `require-release-signing`)
│   │   └── src/
│   │       ├── main.rs, app_runtime/ (init/{mod,locked,tunnel_setup,bg_tasks}), events.rs, event_dispatch.rs, user_event_dispatch.rs, user_event_ops.rs
│   │       ├── assets.rs, compositor.rs, installer/, instance_bootstrap.rs, limiter.rs, locale_strings.rs, mcp_bridge.rs, translator/, updater/, vault_hello/, window_manager/, window_subclass/
│   │       ├── browser/                      # SharedTabEnvManager integration, bg_pool.rs, engine_types.rs, nav_stack.rs, focus_cutouts, forgetful/, fullscreen_split/, ipc_{data,extensions/,media_ai,profiles,router,security,sync/handlers_deferred/,tab_groups,tabs,tunnel,v4/ (incl. glance_webview.rs),vault/handlers_autofill/ (inline_autofill, mod, password_prompts),workspaces}, layout_chrome, pilot_runner/, process_attribution, proxy_record, pwa_launcher, rag_manager, session_*, shortcuts_handler, sidebar_app, state, tab_*, task_scheduler, telemetry_worker, window_bounds, work_orchestrator/
│   │       └── webview2_hooks/               # env_manager/, cdp/ (incl. ax_tree.rs, capture.rs), context_menu.rs, extensions/ (incl. crx.rs), navigation_gate/ (incl. BounceTracker), resource_filter.rs (incl. CNAME worker), autofill, cutouts, downloads, ipc_bridge
│   ├── aether-shell-native/                  # compositor.rs (DWM Mica/Acrylic/Corners), hit_test.rs (WM_NCHITTEST/Snap), layout.rs (split bounds), theme.rs
│   ├── aether-platform/                      # Zero-OS-dependency platform trait contracts, DTOs & mocks
│   ├── aether-platform-win/                  # Windows 11 implementation (backdrop, governor, secure_store, telemetry)
│   ├── aether-platform-linux/                # Experimental Linux skeleton (procfs/PSI/DRM-fdinfo, systemd, POSIX/oo7, Wayland/X11)
│   ├── aether-engine-api/                    # Canonical BrowserEngineBackend, extension host traits & CompositeEngineRouter
│   ├── aether-engine-cef/                    # Standalone experimental CEF stub crate (`cef-native` optional; not wired into `aether-app`)
│   ├── aether-pilot/                         # lib (PilotSlot), agent_loop, checkpoints, expeditions, firewall, mcp, memory, perception, policy, rag, scheduler, skills, tidy_boost
│   ├── aether-sync-server/                   # Self-hosted Sync v2 & zero-knowledge X25519 pairing relay (handlers, http_proto, lib, namespace, pairing, rate_limit, storage)
│   ├── aether-cli/                           # Standalone `aether` CLI & stdio MCP server (args, bridge_client, lib, main, mcp)
│   └── aether-chrome-gpui/                   # [EXCLUDED, edition 2024] Standalone experimental GPUI outer chrome prototype
├── workers/sync-relay/                       # Cloudflare Workers + R2 + D1 Sync v2 relay (6-module split: auth, index, namespaces, pairing, rateLimit, sendTab; requires SYNC_HMAC_PEPPER)
├── installer/linux/                          # Experimental AppImage/Flatpak packaging scripts & desktop/metainfo
├── fuzz/                                     # 8 cargo-fuzz targets (net_ssrf, omnibox, shield_threat, vault_envelope, sync_http_proto, webdav_hrefs, sync_delta_checkpoint, pilot_parsers)
├── scripts/                                  # ui-e2e-gate.ps1, sign-release-ed25519.mjs, sign-azure.ps1, sign-pfx.ps1, lint-frontend.mjs
├── src/
│   ├── shared/                               # Canonical TS types, design-tokens.json -> generatedTokens.ts, IPC channels/events/api (`APP_VERSION` 4.6.2)
│   └── renderer/src/                         # React 19 UI (shell/, store/, services/nativeTransport/*, previewFallback/*, i18n/locales/* [8 locales], components/)
├── tests/                                    # 72 Vitest test files (unit, DOM, parity, WCAG 11-theme semantic/favicon matrix & v4.6.2 closure regressions)
└── docs/                                     # PRD, PRD-01..03, Architecture, Security & Performance
```

### Platform & Backend Status
- **Windows 10/11 `x64`:** Full primary target.
- **Linux (`aether-platform-linux`, `.github/workflows/linux-ci.yml`, `installer/linux/`):** Experimental/in-development. Linux CI verifies format, tests, and Clippy across the 12 Linux-portable crates (`aether-core`, `aether-shield`, `aether-vault`, `aether-tunnel`, `aether-platform`, `aether-platform-linux`, `aether-engine-api`, `aether-engine-cef`, `aether-pilot`, `aether-shell-native`, `aether-sync-server`, `aether-cli`).
- **CEF (`aether-engine-cef`):** Standalone experimental stub crate (`capture_preview_png` returns `Unsupported`; optional `cef-native` feature inside `aether-engine-cef`). It is **not** a dependency or Cargo feature of `aether-app` (`aether-app` defines only `default` and `require-release-signing`).
- **`aether-chrome-gpui`:** Standalone experimental GPUI prototype (`edition = "2024"`), excluded from the default Cargo workspace and without a workspace lockfile.
- **macOS / iOS / iPadOS / Android:** Not yet supported.

---

## 3. IPC Architecture & Current v4.6.2 Channels

### 3.1 Renderer ↔ Rust Transport (`window.ipc` JSON-RPC)
- **Request:** `nativeTransport/*` sends `window.ipc.postMessage(JSON.stringify({ id, channel, args }))` exclusively from `chrome_webview` (`aether-chrome://localhost`).
- **Dispatch:** `browser/ipc_router.rs` routes by domain prefix to modular handlers (`ipc_tabs`, `ipc_workspaces`, `ipc_security`, `ipc_tunnel`, `ipc_vault`, `ipc_sync`, `ipc_extensions`, `ipc_media_ai`, `ipc_v4`, etc.).
- **Response & Events:** Rust responds via `window.__aetherResolve(id, ok, payload)` and pushes events via `window.__aetherEmit(channel, payload)` (including `event:tabs-updated`, `event:tab-patch` for single-tab metadata deltas, `event:tab-metrics-updated`, `event:max-button-hover` for native Win11 Snap Layouts button state sync, `event:space-route-prompt`, `event:pilot-checkpoint`, `event:ai-stream-chunk`, `event:vault-status`, `event:workspaces-updated`, `event:groups-updated`, `event:pwa-apps-updated`).
- **Preview Fallback:** Outside WebView2, `previewFallback/*` supplies matching mock implementations for `pnpm dev` and Vitest.

### 3.2 Key IPC Domains (Including v4.6.2 Additions)
| Domain | Key Channels |
| :--- | :--- |
| `app:*` / `window:*` / `updater:*` | `app:get-snapshot`, `chrome:ready`, `window:set-insets`, `window:set-overlay-visible`, `window:set-overlay-cutouts`, `updater:{get-state,check,download,install-and-restart}` |
| `tab:*` / `tabs:*` / `group:*` / `split:*` / `glance:*` | Tab lifecycle, hibernation, split view, thumbnails, reader view, 5,000-match find-in-page, `F12` DevTools toggle, normalized `GlanceState` open/close |
| `workspace:*` | `workspace:{create,update,switch,delete}`, fail-closed biometric `workspace:unlock` (optional `masterPassword` fallback), validated `externalAgentPolicy` CRUD, `SpaceRouteBehavior::Ask` prompt payloads |
| `security:*` / `shield:*` | Shield config/overrides/stats/filter-lists, `security:get-audit`, **`security:get-bounce-status`**, **`security:purge-bounce-trackers`**, **`security:add-bounce-protected-origin`**, **`security:remove-bounce-protected-origin`** |
| `tunnel:*` | `tunnel:{get-status,set-mode,update-config,new-tor-circuit,test-connection}`, **`tunnel:get-workspace-lanes`**, **`tunnel:set-workspace-lane`**, **`tunnel:remove-workspace-lane`** |
| `vault:*` | Session/Hello/passwords/cards/addresses/TOTP/HIBP, **`vault:passkeys-{list,create,delete}`**, **`vault:ssh-{list,generate,import,sign,delete}`**, **`vault:api-secrets-{list,save,get,export-env,delete}`** |
| `sync:*` | `sync:{get-status,setup-key,configure,export-bundle,import-bundle,run-now,disconnect,create-pairing,join-pairing,set-tier,byoc-sync-now}`, **`sync:send-tab`**, **`sync:poll-sent-tabs`** |
| `pilot:*` / `ai:*` / `work:*` / `rag:*` / `voice:*` | `pilot:{status,set-posture,tidy-tabs,generate-boost,checkpoint-approve,checkpoint-reject,memory-*,run-start,run-cancel,run-status,skills-*,tasks-*}`, `ai:{chat,chat-stream,summarize-tab,rewrite-selection,capture-tab-screenshot,list-models,cancel}`, `work:{expedition-start,expedition-cancel,canvas-get,canvas-export-md}`, `rag:{search,reindex,clear}`, `voice:{start,stop,status,model-download}` |
| `pwa:*` / `extensions:*` / `folders:*` | `pwa:{list,inspect-manifest,install-app,launch-app,remove-app}` (unwrapped `PwaManifestSummary | null` on inspect, `shortcutPath` on install), `folders:{upsert,delete,refresh-live}` (SSRF-safe HTTPS `liveItems`), `extensions:*` (shared `aether_core::extensions_pkg` CRX2/CRX3 verified install/manage/remove) |

- **Bootstrap-Superseded Public `AetherAPI` Methods (`312/312` Contract Parity):** Eight IPC methods remain intentionally exposed on `AetherAPI` (`src/shared/ipc/api.ts`) even though initial hydration now comes through `app:get-snapshot`: `tabs.translate`, `zoom.get`, `zoom.set`, `downloads.list`, `settings.get`, `boosts.list`, `tunnel.getStatus`, and `sync.getStatus`. They are retained as documented public contract methods so `tests/ipc-rust-parity.test.ts` stays at `312/312` with zero breaking removals.

### 3.3 Live MCP Bridge (`mcp_bridge.rs` ↔ `aether-cli`)
```mermaid
sequenceDiagram
    participant Agent as MCP Client (stdio)
    participant CLI as aether-cli (aether mcp-serve)
    participant Pipe as Named Pipe (aether-mcp-{sid_hex}-{hash_hex})
    participant App as aether-browser (UserEvent::McpBridgeRequest)
    participant Pilot as PilotSlot + Firewall + CheckpointAuthority

    CLI->>CLI: Read data_dir/mcp-bridge.json (256-bit token)
    Agent->>CLI: JSON-RPC 2.0 tools/call
    CLI->>Pipe: { token, id, method, params }
    Pipe->>Pipe: Constant-time bearer check (-32001 on mismatch)
    Pipe->>App: Forward UserEvent::McpBridgeRequest
    App->>Pilot: Check posture (!Pure), ExternalAgentPolicy, CheckpointGrant, dom_node_hash
    Pilot-->>App: Allowed result or -32003 / -32004 / -32005 error
    App-->>Pipe: McpBridgeResponse
    Pipe-->>CLI: JSON-RPC line
    CLI-->>Agent: JSON-RPC 2.0 response
```
- **9 MCP Tools:** `aether_tabs_list`, `aether_open_url`, `aether_read_ax_tree`, `aether_tidy_tabs`, `aether_space_route_test`, `aether_screenshot`, `aether_navigate`, `aether_click`, `aether_type`.
- **Offline Fallback:** Passing `--state <path>` or setting `AETHER_STATE_FILE` runs `aether-cli` offline against a state file without connecting to a running browser pipe.

---

## 4. Data Persistence Schemas

All state resides under `%APPDATA%\AetherBrowser\` managed by `aether-core::storage` with a 250 ms debounced writer, atomic temp-file renames, exclusive `profile.lock`, and NTFS user-only DACLs (`harden_path_user_only_acl`) on sensitive files.

| File | Owner | Format / Security |
| :--- | :--- | :--- |
| `settings.json`, `workspaces.json`, `groups.json`, `bookmarks.json`, `history.json`, `permissions.json`, `downloads.json`, `boosts.json`, `reading-list.json`, `notes.json`, `session.json`, `session-snapshots.json` | `aether-core` | CamelCase JSON (`aiApiKey` sealed via Windows DPAPI; Private workspaces excluded from `session.json` and `history.json`) |
| `session.active`, `profile.lock` | `aether-core` | Crash-recovery sentinel & exclusive OS profile lock |
| `vault.enc.json` | `aether-vault` | **AES-256-GCM Encrypted (v4)** — Passwords, TOTP, Cards (`card:` AAD), Addresses (`address:` AAD), Passkeys (`ES256`/`EdDSA`), SSH Keys (`Ed25519`/`P-256`), Workspace API/Env Secrets; whole-vault HMAC-SHA256; NTFS user-only DACL |
| `vault.hello.json` | `aether-app` | Windows Hello v2 (`tpm-cng` RSA-2048 OAEP or `dpapi-fallback`) |
| `vault.lockout.json` + local pepper | `aether-vault` | Lockout counter MAC bound to DPAPI-sealed pepper + vault header tag |
| `sync.state.json`, `sync_tier.json`, `sync_v2_byoc.json` | `aether-core` / `aether-app` | DPAPI-sealed root key, bearer token, pending X25519 pairing secrets (`roomToken`, `pairingSecret`, `skA`), WebDAV password/token, DPAPI-sealed `sync_v2_byoc.json` (`AETHERSYNCBYOC1:`), relay cursors (`relayLastDeltaSeq`, `relayCheckpointEtag`, `relayLastSendTabSeq`), CRDT tombstones; all three wiped on `sync:disconnect` / Panic Burn |
| `pilot_memory.json`, `pilot_skills.json`, `pilot_tasks.json`, `pilot_rag_index.json` | `aether-pilot` / `aether-app` | Atomic owner-only hardened JSON stores; `pilot_rag_index.json` excludes private/forgetful/`strict_isolation` records; cleared/stopped on `Pure` downgrade (`voice-models/` stores opt-in local Whisper weights only when explicitly downloaded) |
| `mcp-bridge.json` | `aether-app` | Owner-only hardened discovery file (`version`, `pipePath`, 256-bit `token`, `pid`, `dataDir`, `createdAtMs`); removed on `Pure` downgrade / exit |
| `filter_lists/` & snapshot cache | `aether-shield` | Cached community filter lists + warm binary engine snapshot |
| `extensions/` | `aether-app` | Verified unpacked MV3 extension directories (`64 MB` / `2,048` file caps) |
| `SharedTabEnvManager` dirs | `aether-app` | Isolated 3-env layout: `chrome_env` (`<data_root>/chrome-ui`, `aether-chrome`), shared `direct_env` (`WebView2Profile` or `<data_root>/direct`), and lazy `tunneled_env` (shared primary UDF with `<data_root>/tunneled` fallback) |

---

## 5. Core State Machines

### 5.1 Two-Tier Tab Suspension, EcoQoS & Hibernation

```mermaid
stateDiagram-v2
    [*] --> Active: Tab Created / Focused
    Active --> BackgroundLive: Another Tab Focused
    BackgroundLive --> Active: User Clicks Tab

    BackgroundLive --> Suspended: Idle >= delay (30s / 10s / 5s)\n(Not Active, Split, Pinned, Audible, Loading, Internal, about:blank)\nTrySuspend() + EcoQoS + HeapProfiler.collectGarbage
    Suspended --> Active: Resume() & Normal QoS

    Suspended --> Hibernated: Idle >= hibernateAfterMinutes OR RAM Hard Limit
    BackgroundLive --> Hibernated: Manual Hibernate (Ctrl+Shift+E)
    Hibernated --> Restoring: User Clicks Tab (New WebView2 in Workspace Container)
    Restoring --> Active

    Active --> Closed
    BackgroundLive --> Closed
    Suspended --> Closed
    Hibernated --> Closed
    Closed --> [*]
```

### 5.2 Split View Bounds, Native Glance WebView2 & Win32 Cutouts
- Chrome reports `{ top, bottom, left, right, cornerRadius, maxButtonRect, glanceStageRect }` via `window:set-insets` (`glance_stage_rect` clamped in `layout_chrome.rs`).
- **Native Glance WebView2 (`ipc_v4/glance_webview.rs`):** Hosts Glance preview pages inside a dedicated native WebView2 child positioned over `glance_stage_rect` rather than an insecure iframe, keeping full web-content isolation.
- `OverlayCutoutSync` tracks `[data-aether-cutout="true"]` rects (popovers, omnibox dropdown, context menus, Space Route confirmation card, toasts) and applies GDI `SetWindowRgn` cutouts on visible child WebView2 HWNDs so overlays remain crisp over live video.
- Full-viewport overlays (`ReaderOverlay`, `RegionCaptureOverlay`, `OnboardingModal`) hide child WebViews via `window:set-overlay-visible(true)`.
- Split View clamps pane ratio to `[0.20..0.80]` with a `4 px` divider using deterministic `compute_split_bounds()` / `compute_split_bounds_n()`.

### 5.3 v4.6.2 Modularization & Quality Gates
- **Backend & Relay Splits:** `workers/sync-relay/src/` is split into 6 focused modules (`auth.ts`, `index.ts`, `namespaces.ts`, `pairing.ts`, `rateLimit.ts`, `sendTab.ts`); `crates/aether-sync-server/src/` into `handlers.rs`, `http_proto.rs`, `lib.rs`, `namespace.rs`, `pairing.rs`, `rate_limit.rs`, and `storage.rs`; `crates/aether-tunnel/src/tor/bridges/` into `discovery.rs`, `mod.rs`, `parse.rs`, and `pt_verify.rs`; and `crates/aether-app/src/browser/ipc_vault/handlers_autofill/` into `inline_autofill.rs`, `mod.rs`, and `password_prompts.rs`.
- **Frontend Unification & God-File Splits:** `src/renderer/src/utils/aiPromptHandoff.ts` unifies all 4 handoff modes (Normal/Private × Closed/Open) with strict in-memory isolation for Private prompts; `useSyncController.ts` delegates to `syncStatusHelpers.ts`, `useSyncKeyActions.ts`, and `useSyncTierActions.ts`; `VaultPage.tsx` splits TOTP polling/display into `pages/vault/VaultTotpCodeDisplay.tsx`; `useVirtualList` supports dynamic `ResizeObserver` measurements and key pruning.
- **CI & Automated Gates:** `pnpm run typecheck`, AST-backed `pnpm run lint` (`scripts/lint-frontend.mjs`, `0` baseline caps), `pnpm run tokens:check` (verifying both `layout/mod.rs` and `theme/tokens.rs`), `pnpm run test` (incl. `ipc-rust-parity.test.ts` split-dispatch + bidirectional timeout exemption checks, `wcag-theme-accent-matrix.test.ts`, and `v462-10of10-closure.test.tsx`), `pnpm run test:build`, `node --test workers/sync-relay/tests/sync_relay.test.mjs`, and `--locked` Cargo test/clippy/build jobs in `.github/workflows/ci.yml` and `release.yml`.
