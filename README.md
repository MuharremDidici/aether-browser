# Aether Browser (v4.7.1)

**A privacy-focused, low-overhead native desktop web browser** built with **Rust (`tao` + `http = "1"` + `webview2-com` + `aether-shell-native`)**, **Unified System WebView2 (`SharedTabEnvManager`)**, Brave's **`adblock-rust`**, **`aether-tunnel` (DoH / Fast-DPI / Arti Tor `.onion` v3 & per-workspace lanes)**, **pure-Rust Vault v4 (Passwords, TOTP, Cards, Addresses, Passkeys, SSH Keys & Workspace API/Env Secrets + TPM-CNG Windows Hello)**, **multi-tier E2EE Sync**, **dual-posture Aether Pilot + local Named Pipe MCP Bridge**, and a **React 19 + TypeScript + Pure Vite 6 + Tailwind** Chrome UI.

> **v4.7.1 Status:** **14 active Cargo workspace crates** (+ `1` excluded standalone experimental crate: `aether-chrome-gpui`, edition 2024) · **`cargo check --workspace --all-targets` & `cargo clippy --workspace --all-targets -- -D warnings` clean** · **`cargo test --workspace`** (`1,176` passed, `0` failed, `3` ignored live-WebView2 tests) · **`pnpm run tokens:check`** (verifying both `layout/mod.rs` and `theme/tokens.rs`), **`pnpm run typecheck`** (all 4 tsconfigs incl. `workers/sync-relay/tsconfig.json`), and **AST-backed `pnpm run lint` (`447` files checked, `0` violations)** · **`pnpm run build`** (`index-BoxgHt9o.js` `654.83 kB` / `179.34 kB` gzip, `icons-vendor-B91XOqrT.js` `78.63 kB` / `14.95 kB` gzip, `react-vendor-Bi39gKLN.js` `223.62 kB` / `69.42 kB` gzip, `index-YZACZTd6.css` `159.24 kB` / `25.27 kB` gzip) · **`74` Vitest test files** (`600` passed, `0` failed, `2` opt-in build-audit skips in `tests/wave3-build-and-css-audit.test.ts`) · **`pnpm run test:build`** (`3/3`) · **`node --test workers/sync-relay/tests/sync_relay.test.mjs`** (`19/19` passed) · **`8` locales** (`en`, `tr`, `de`, `fr`, `es`, `ar`, `he`, `fa`) with 100% key/placeholder parity (**`2,227` keys**) verified by `tests/i18n-parity.test.ts` · **`8` fuzz targets** (`fuzz/Cargo.lock`, 543 packages; compiles on Linux/clang libFuzzer — host MinGW `g++.exe` cannot compile `libfuzzer-sys@0.4.13` `FuzzerExtFunctionsWindows.cpp`).

---

## Architecture Overview

Aether eliminates Electron and Node.js completely. Its primary Windows 10/11 (`x64`) host runs a compiled Rust executable (`aether-browser.exe`, built on `tao` + `http = "1"` + `webview2-com`) paired with **`SharedTabEnvManager`** (3 isolated WebView2 environments: `chrome_env` for `chrome_webview` UI, `direct_env` for direct web tabs, and a lazy `tunneled_env` created only when tunneling is active) and **`aether-shell-native`** (a lean Win32 DWM Mica/Acrylic, Rounded Corners, `WM_NCHITTEST` / Snap Layouts, theme token, and multi-pane split-bounds crate). All browser chrome UI is rendered in **React 19 + TypeScript + Vite 6 + Tailwind** embedded via `rust-embed` over `aether-chrome://localhost`.

| Capability | Implementation (v4.7.1) |
| :--- | :--- |
| **Host & Window Shell** | Pure Rust (`tao` + `http = "1"` + `webview2-com`) + `aether-shell-native` (Win32 DWM Mica/Acrylic, `WM_NCHITTEST`, Snap Layouts, multi-pane split bounds) |
| **UI Chrome** | React 19 + TypeScript + Pure Vite 6 + Tailwind (`out/renderer/` embedded via `rust-embed`, served strictly on `aether-chrome://localhost`) |
| **Web Engine** | System WebView2 (`SharedTabEnvManager`: isolated `chrome_env`, `direct_env`, + lazy `tunneled_env`); standalone experimental `aether-engine-cef` crate (in-memory stub, not wired into `aether-app`) |
| **Network Shield** | **2 `adblock::Engine` instances** (`content_engine` + `malware_engine`) + `tracker_rule_hashes` / `annoyance_rule_hashes`, live updater (incl. AdGuard Turkish), **CNAME uncloaking**, and **Bounce-tracking defense** |
| **Privacy Tunnel** | Lazy 0-thread `aether-tunnel`: DoH, Fast-DPI TLS SNI splitting, embedded Arti Tor (`arti-client 0.49`, default feature `tor`, bridges, exit country, circuit rotation, **`tor_ephemeral_private: true` default** protecting logins on Tor exit, `.onion` gated to Tor mode), custom upstream proxy, and per-workspace **`WorkspaceLaneRouter`** |
| **Encrypted Vault v4** | `scrypt` (`log_n = 17` prod / `12` test), AES-256-GCM + domain-separated AAD, HMAC-SHA256, `zeroize`: **Passwords, TOTP, Payment Cards, Addresses, Passkeys (`ES256`/`EdDSA`), SSH Keys (`Ed25519`/`P-256`), Workspace API/Env Secrets**, and Windows Hello (TPM-CNG RSA-2048 OAEP + DPAPI fallback) |
| **Multi-Tier E2EE Sync** | Local `.aethersync` bundles · **Tier 1 Sync v2 Relay** (`aether-sync-server` & Cloudflare Workers + R2/D1 `workers/sync-relay`) · **Tier 2 BYOC** (`ByocFsTransport` & `ByocWebDavTransport`) · **Tier 3 BYOS HTTPS** (`ETag`/`If-Match` + SSRF DNS pinning) |
| **AI & Agent Control (Faz 1–4)** | Dual-posture `PilotSlot` (`Pure` zero-alloc/zero-thread/zero-pipe/zero-mic, `Assist`, `Pilot`), 4-layer `PromptInjectionFirewall`, multi-tab `@tab` context + `MemoryStore` + `@ai`/`/ai` + selection rewrite (Faz 1), native tool-calling ReAct loop + live `dom_node_hash` TOCTOU (Faz 2), `Aether Work` (`aether://work`), declarative `Skills`, Layer-2-gated multimodal Vision (Faz 3), offline `HybridRagIndex`, opt-in local Whisper `.wav` file transcription (SHA-256 pinned, zero cloud audio upload, no live mic capture yet), `UnifiedActionPolicy`, and bounded scheduled tasks (auto-pausing/checkpointing until interactive Aether Work approval) (Faz 4), plus authenticated Named Pipe **MCP bridge** (`aether-cli`, **9 MCP tools**) |
| **Extensions** | MV3 via WebView2 `AddBrowserExtension` with shared **`aether_core::extensions_pkg`** zip-slip-safe extractor (`64 MB` / `2,048` files) and **CRX2/CRX3 cryptographic signature verification** (`RSA-SHA256`, `ECDSA P-256`, `Ed25519`, multi-proof `any()` match on `SignedData.crx_id`) |

---

## Key Features

### Low-Overhead Engine, EcoQoS & GX+ Resource Limiters
- **Two-Tier Tab Suspension & Hibernation:**
  - **Tier 1 (`ICoreWebView2_3::TrySuspend()`):** Freezes hidden background tabs after the configured Eco delay (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 5 s`; disabled in `Performance`), sparing active, split-view, pinned, audible, loading, internal (`aether://`), and `about:blank` tabs.
  - **Tier 2 (Full Hibernation):** Destroys idle child WebViews (**0 MB renderer RAM**, 0 OS PIDs), retaining only lightweight metadata in Rust until restored.
- **Event-Driven `Condvar` Ticker & Real Windows EcoQoS:** Adaptive `Condvar` wakeup replaces fixed high-frequency polling, applying Windows **EcoQoS** (`ProcessPowerThrottling` ExecutionSpeed + `BELOW_NORMAL_PRIORITY_CLASS`), PID-filtered working-set trimming, and CDP `HeapProfiler.collectGarbage` when `aggressiveGc` is enabled.
- **GX+ Resource Limiters (`crates/aether-app/src/limiter.rs` & CDP):** Win32 Job Object CPU rate cap (10%–100%), progressive RAM limiter with hard-limit auto-hibernation, and CDP `Network.emulateNetworkConditions` bandwidth throttling.
- **3-Environment WebView2 Architecture (`SharedTabEnvManager`):** Runs isolated `chrome_env` (`chrome_webview`, `aether-chrome://` scheme) separately from workspace web tabs in `direct_env` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`) over HTTP/3 QUIC, plus a lazy `tunneled_env` created only when tunneling is requested.
- **Responsive Chrome UI & Win32 Cutouts:** Granular split React contexts isolate telemetry (`TabMetricsContext`) from chrome trees; `aether-chrome://localhost/favicon/<hash>` (256-entry LRU) and `/thumb/<tab_id>` (24-entry / 6 MB `CapturePreview` PNG LRU) eliminate base64 IPC churn; `OverlayCutoutSync` applies `SetWindowRgn` cutouts over live video.
- **Aether-Scoped Telemetry & DXGI/PDH GPU Metrics:** `telemetry_worker.rs` scopes `sysinfo` refreshes to Aether's host PID and tracked WebView2 child PIDs, enriched with Windows **DXGI VRAM**, **PDH GPU engine `%`**, and adapter name. Savings indicators are labeled as estimates.

### Shield, Privacy & Threat Protection (`crates/aether-shield`)
- **Dual-Engine `adblock-rust` Architecture:** Uses **2** `adblock::Engine` instances (`content_engine` + `malware_engine`) paired with **`tracker_rule_hashes`** and **`annoyance_rule_hashes`** so ad, tracker, malware/cryptominer, and annoyance toggles remain independently controllable without duplicating full engines. Evaluates requests in a fast single-pass path with `$redirect` surrogates (`204 No Content` fallback), warm binary snapshot caching, and off-thread recompilation.
- **Live Filter List Updater:** Fetches community ABP/uBO lists over SSRF-safe HTTPS (`15 MiB` cap, 5-hop redirect validation, `ETag`/`If-Modified-Since` `304` caching), including EasyList, EasyPrivacy, uBlock Origin Filters, uBlock Quick Fixes, uBlock Annoyances & Cookie Notices, uBlock Badware & URLHaus Malware, URLHaus Malware Domains, **AdGuard Turkish**, and Peter Lowe's Ad & Tracking List. Remote/custom lists are stripped of `TRUSTED_SCRIPTLET_PERMISSION`.
- **CNAME Uncloaking (`cname.rs`, `resource_filter.rs`):** Maintains a bounded TTL `CnameCache` (max `2,048` entries, `300 s` TTL / `60 s` error backoff) populated asynchronously by a non-blocking background `"aether-cname-doh"` DoH worker (`sync_channel(256)` via `try_send`; `application/dns-json` for Cloudflare/Google and RFC 8484 wire format for Quad9/Mullvad/AdGuard/NextDNS/custom, with proxy/Tor clearnet skip and random DNS TX ID). Evaluates chains synchronously via `shield.evaluate_cname_chain(...)`: blocks matched cloaked requests (`204` + `ShieldBlockedRequest`) and tags cloaked hosts to strip outgoing `Cookie` headers (WebView2 COM response headers are read-only, so `Set-Cookie` cannot be rewritten post-response).
- **Bounce-Tracking Defense (`bounce.rs`, `navigation_gate/`):** `BounceTracker` detects automated `< 2000 ms` redirect chains lacking user gestures on intermediate origins and queues non-protected origins for delayed origin storage purging (via CDP `clear_origin_storage_cdp` or pending origin burns when no live tab exists). Exposes `security:get-bounce-status`, `security:purge-bounce-trackers`, `security:add-bounce-protected-origin`, and `security:remove-bounce-protected-origin`.
- **Built-In-Only Scriptlets, Anti-FP & Safe Browsing:** Injects cosmetic CSS, cookie banner dismissal, and anti-fingerprinting with zero page-visible `window.__aether*` globals (`WeakSet`/`WeakMap`/non-registered `Symbol()`), `Sec-GPC: 1`, SmartScreen default-on for web tabs, real WebView2 Tracking Prevention (`STRICT`/`BALANCED`/`NONE`), RFC 3492 IDN homograph checks, and fail-closed scheme allowlists.

### Aether Tunnel & Per-Workspace Routing (`crates/aether-tunnel`)
- **Modes:** `Off` (lazy 0-thread startup), `Doh` (fail-closed DoH with persistent TLS `DohConnPool`), `FastDpi` (TLS SNI splitting), `Tor` (embedded Arti Tor via `arti-client 0.49`, default feature `tor`, supporting pluggable transport bridges, exit country, circuit rotation, **`tor_ephemeral_private: true` default** protecting logins/cookies/autofill on Tor exit, and **`.onion` v3 strictly gated to Tor mode**), and `Proxy` (custom upstream proxy).
- **Per-Workspace `WorkspaceLaneRouter`:** Wired end-to-end across `aether-tunnel` (`ProxySharedState`), `ipc_tunnel.rs`, and shared IPC contracts via `tunnel:get-workspace-lanes`, `tunnel:set-workspace-lane`, and `tunnel:remove-workspace-lane`. Routes workspace traffic according to `WorkspaceRouteMode` (`direct`, `doh3-only`, `dpi-ech-bypass`, `tor`, `custom-proxy`; `wire-guard` is unimplemented/rejected by `validate_workspace_route_mode` and disabled as "Coming Soon" in the UI) with composite **`(workspace_id, etld1)`** Tor isolation (`composite_isolation_key`), per-workspace `tor_exit_country` override, and single `Proxy-Authorization` lane extraction.
- **Hardening:** Constant-time `407` proxy authentication with failure rate limiting, `BasicAuthenticationRequested` gated on both `uri_matches_local_proxy` and `auth_realm`, `X-Aether-No-Lan: 1` clearnet DNS leak prevention, and strict SSRF/Teredo/short-octal-hex IPv4/cloud-metadata blocking.

### Pure-Rust Vault v4 & Windows Hello (`crates/aether-vault`, `vault_hello.rs`)
- **Vault v4 (`VAULT_VERSION_V4`):** 10-char minimum master password, `scrypt` (`log_n = 17` prod / `12` test, 32-byte salt), per-entry AES-256-GCM + domain-separated AAD, whole-vault HMAC-SHA256, DPAPI-pepper-bound `vault.lockout.json` MAC, NTFS user-only DACLs, monotonic idle auto-lock, and `zeroize` on lock/drop.
- **Secrets & Developer Credentials:**
  - **Passwords & Autofill:** Closed Shadow-DOM inline autofill pill (zero `window.__aether*` globals), CSPRNG generator, Vault Health, and HIBP k-anonymity breach checks.
  - **TOTP:** Pure-Rust RFC 6238 2FA generator.
  - **Payment Cards & Addresses:** Encrypted with `card:` / `address:` AAD domain separation.
  - **Passkeys (`vault:passkeys-{list,create,delete}`):** Software passkeys (`ES256` / `EdDSA`).
  - **SSH Keys (`vault:ssh-{list,generate,import,sign,delete}`):** Ed25519 / P-256 key generation, unencrypted OpenSSH/raw import (with pubkey verification and zeroization), signing, listing, and deletion.
  - **Workspace API / Env Secrets (`vault:api-secrets-{list,save,get,export-env,delete}`):** Encrypted API keys/env vars with save, list, auto-clearing reveal, `.env` export, and delete.
- **Windows Hello v2:** Hardware-backed **TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP) with entropy-bound DPAPI fallback (`protection: "tpm-cng" | "dpapi-fallback"`) and CredUI `EqualSid` caller verification.

### Multi-Tier Zero-Knowledge E2EE Sync (`crates/aether-core/src/sync/`, `workers/sync-relay`, `aether-sync-server`)
All synced payloads are encrypted client-side before leaving the device using `scrypt` + RFC 5869 `HKDF-SHA256` + `AES-256-GCM` + `HMAC-SHA256`:
- **Local `.aethersync` Bundles:** Atomic export/import of encrypted LWW + Tombstone CRDT snapshots.
- **Tier 1 — Sync v2 Relay (`SyncRelayV2Client`):** Works with self-hosted **`crates/aether-sync-server`** or Cloudflare Workers + R2/D1 (**`workers/sync-relay`**, which fails closed with HTTP `500` when the required **`SYNC_HMAC_PEPPER`** secret is unset). Uses **ephemeral X25519 Diffie-Hellman + client-only 80-bit `pairing_secret`** zero-knowledge pairing (opaque CSPRNG `roomToken` / `X-Pairing-Token`, `DELETE /v2/pair/:room_id` on consume; legacy `X-Pairing-Code`/`pairingCode` rejected), paginated delta push/pull (`AED2`), safe `X-Compacted-Through-Seq` `ETag`/`If-Match` CAS compacted checkpoints, and a broadcast-preserving Send-Tab continuity inbox (`sync:send-tab`, `sync:poll-sent-tabs`). HTTPS-only + SSRF DNS pinning by default (`allow_loopback_http` opt-in strictly for loopback self-hosting/tests). Offline pairing requires a 256-bit recovery secret or `>= 12`-char passphrase. `sync_v2_byoc.json` is DPAPI-sealed (`AETHERSYNCBYOC1:`) and wiped with `sync.state.json` and `sync_tier.json` on `sync:disconnect` / Panic Burn (`wipe_sync_state`).
- **Tier 2 — BYOC (`ByocFsTransport` & `ByocWebDavTransport`):** Folder-backed synced cloud storage (`ByocFsTransport`) plus wired **`ByocWebDavTransport`** with DPAPI-sealed Basic password or Bearer token credentials (only boolean `hasWebdavPassword` / `hasWebdavToken` flags are surfaced to the UI).
- **Tier 3 — BYOS HTTPS:** Optional Bring-Your-Own-Server HTTPS client with `ETag`/`If-Match` optimistic concurrency, `redirects(0)`, and SSRF DNS pinning.

### Aether Pilot (Faz 1–4), AI & Authenticated Local MCP Bridge (`crates/aether-pilot`, `voice_local.rs`, `mcp_bridge.rs`, `aether-cli`)
- **Dual-Posture `PilotSlot`:** `Pure` guarantees zero heap allocations, zero background threads, zero pipes/sockets, zero RAG memory, and zero mic handles; downgrade cancels expeditions, stops scheduled tasks, clears RAG, shuts down local Whisper, and tears down the MCP bridge.
- **4-Layer `PromptInjectionFirewall`:** (1) Rotating CSPRNG nonce `<untrusted_web_data nonce="...">` + tag-breakout neutralization, (2) local-only LLM gate for private/forgetful/`strict_isolation` workspaces across text, multi-tab context, and vision screenshots, (3) session taint tracking, and (4) hidden Unicode Tag/bidi/zero-width + markdown/HTML beacon stripping.
- **Faz 1–4 Capabilities:** Multi-tab `@tab` DOM context, `MemoryStore` CRUD (`pilot_memory.json`), `ai:rewrite-selection`, Omnibox `@ai`/`/ai`, and gated context-menu AI actions (Faz 1); multi-provider native tool-calling ReAct loop (`agent_loop.rs`, `pilot_runner.rs`) with live `build_verify_handle_script` TOCTOU and `CheckpointModal` (Faz 2); isolated `Aether Work` (`aether://work`, `expeditions.rs`, GFM export), declarative `Skills` (`skills.rs`, `AiSkillsDrawer.tsx`), and zero-disk-write CDP viewport Vision (`cdp/capture.rs`) (Faz 3); offline Okapi BM25 + 64-dim `i8` vector + RRF `HybridRagIndex` (`rag.rs`, `rag_manager.rs`, private/forgetful/strict excluded), opt-in local Whisper **`.wav` file transcription** (`voice_local.rs`, SHA-256 pinned GGML models, zero cloud audio upload, **no live mic capture yet**), `UnifiedActionPolicy` (`policy.rs`), and `BoundedScheduler` (`scheduler.rs`, `task_scheduler.rs`, pausing/checkpointing headless Tier 2/3 actions until an interactive Aether Work session) (Faz 4).
- **Local Named Pipe MCP Bridge (`aether-cli`):** Listens on `\\.\pipe\aether-mcp-<16hex>` (Windows, user-only DACL, `PIPE_REJECT_REMOTE_CLIENTS`) or Unix domain socket, authenticated by a 256-bit CSPRNG bearer token stored in owner-only hardened `<data_dir>/mcp-bridge.json` (constant-time token check, `-32001` on bad/missing token, removed on drop). `aether-cli` exposes **9 MCP tools** (`aether_tabs_list`, `aether_open_url`, `aether_read_ax_tree`, `aether_tidy_tabs`, `aether_space_route_test`, `aether_screenshot`, `aether_navigate`, `aether_click`, `aether_type`) with auto-discovery or `--bridge <path>`, plus offline `--state` fallback.

### Workspace Hardening, Glance & Standalone PWA Launcher
- **Fail-Closed Biometric Workspace Unlock:** `bypassForTest` is strictly gated behind `#[cfg(test)]` (always `false` in production). When OS Hello is unavailable, unlock fails closed unless a valid Vault master password is supplied (`outcome: "vault-password-fallback"`).
- **Per-Workspace `externalAgentPolicy` CRUD:** Canonical policies (`"blocked" | "read-only" | "interactive-with-checkpoints" | "autonomous-localhost"`) validated in `workspace:update` and configurable in `WorkspacePopover.tsx`; private workspaces are always forced to `"blocked"`.
- **`SpaceRouteBehavior::Ask` Prompt Flow:** Emits `event:space-route-prompt` carrying source/target workspace metadata and renders a cutout-tracked confirmation card (`Switch Space` / `Stay Here`).
- **Windows Start Menu `.lnk` PWA Shortcuts & Standalone Launch:** `pwa_launcher.rs` creates/removes Start Menu `.lnk` shortcuts under `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Aether Apps\` via Win32 `IShellLinkW` + `IPersistFile` (non-Windows `.desktop` fallback) and launches standalone windows via `--app`, `--pwa`, and `--workspace` CLI flags (with SSRF/URL and filename validation).
- **Glance Preview Overlay:** Hardened `GlanceOverlay.tsx` supports promote-to-tab, promote-to-split, clean-URL copy, HTTPS/warning badges, and synchronized cutout regions.

### Productivity, Onboarding & Localization
- **3-Step Onboarding & 8-Locale Parity:** `OnboardingModal.tsx` detects OS UI language (`GetUserDefaultUILanguage`) across **8 locales (`en`, `tr`, `de`, `fr`, `es`, `ar`, `he`, `fa`)** verified by `tests/i18n-parity.test.ts`.
- **Streaming Privacy-First AI (`ai:chat-stream` & `ai:cancel`):** Real-time token streaming from Local Ollama or BYOK (DPAPI-encrypted `aiApiKey`), guarded by `PromptInjectionFirewall`.
- **Browser Data Importer:** Multi-profile detection (`Default` + `Profile 1..N`) across Chrome, Edge, Brave, Opera, Opera GX, Vivaldi, and Firefox (bookmarks, history, and CSV passwords).
- **Modern Tab Suite:** Horizontal & Vertical Tabs (`Alt+Shift+V`), Tab Groups, Auto Tab Islands, Pinned Tabs, Split View (`Ctrl+\`), Visual Tab Switcher (`Ctrl+Shift+Y`) with `CapturePreview` thumbnails, docked right `SidebarAppWebView` (`260..=640 px`), Multi-Profile switcher (`--profile=<id>`), Reader View + TTS, Cross-Frame/Shadow-DOM Find-in-Page (up to 5,000 matches), Mouse Gestures, Site Boosts, Focus Timer, Quick Notes, Reading List, Saved Sessions, and `F12` DevTools toggle.

---

## Honest Scope & Platform Status

- **Windows 10 / 11 (`x64`) — Primary Full Target:** Full support for WebView2 (`SharedTabEnvManager`), DWM Mica/Acrylic, TPM-CNG Windows Hello, DPAPI, NTFS DACLs, EcoQoS, Job Object CPU caps, DXGI/PDH GPU telemetry, Start Menu `.lnk` PWA shortcuts, and Named Pipe MCP bridge.
- **Linux — Experimental / In-Development:** `aether-platform-linux` (portable procfs/PSI/DRM-fdinfo parsers, systemd scope builder, POSIX/oo7 store, Wayland/X11 backdrop), `.github/workflows/linux-ci.yml` (format, test, and Clippy across the 12 Linux-portable workspace crates), and `installer/linux/` (`build-appimage.sh`, `org.aetherbrowser.Aether.yml` Flatpak manifest, `.desktop`, metainfo). Not yet at feature parity with Windows desktop app packaging.
- **CEF Backend — Experimental / Standalone Stub:** `crates/aether-engine-cef` is a standalone experimental crate (in-memory stub with `capture_preview_png` returning `Unsupported`, `cef-native` opt-in). It is **not** a dependency or Cargo feature of `aether-app`, and CEF binaries are not bundled with Aether.
- **`aether-chrome-gpui` — Excluded / Experimental (`edition = "2024"`):** Standalone GPUI chrome prototype excluded from the default Cargo workspace (no workspace `Cargo.lock`).
- **Local Voice (Whisper) — `.wav` File Transcription Only:** Opt-in local Whisper currently transcribes user-selected `.wav` files (<= 10 MiB, SHA-256 pinned GGML weights, zero cloud audio upload). **Live microphone capture is not yet implemented.**
- **Faz 4 Scheduled Tasks — Checkpoint-Gated:** Bounded headless scheduled tasks pause at `PausedForCheckpoint` until approved/resumed in an interactive Aether Work session.
- **v4.7.1 High-DPI & Windows Accessibility TextScaleFactor Hotfix:** Fixed `chrome_webview` (`RasterizationScale × ZoomFactor`) vs `window.scale_factor()` coordinate-space mismatch causing sidebar/top-bar WebView2 overlap and shifted `SetWindowRgn` cutouts on monitors with Windows Text Size scaling (e.g. `120%`) or persisted Chrome zoom; pinned `SetZoomFactor(1.0)` + `ICoreWebView2Controller3` (`USE_RAW_PIXELS`, `RasterizationScaleChanged`, `ZoomFactorChanged`), added self-calibrating `effective_chrome_scale` across all Rust layout/cutout/`HTMAXBUTTON` paths with unified edge rounding, float-safe `ChromeLayoutInsets`, maximized MPO preservation on `focus_cutouts`/`glance_webview`, `ScaleFactorChanged` + `chrome:ready` re-layout, frontend DPR/viewport telemetry + `matchMedia(dppx)` / `visualViewport` listeners + `Ctrl+Wheel` Chrome zoom guard, post-commit `AnchoredPopover` cutout sync, non-wrapping Turkish `ControlCenterFooter`, and narrow-window `AuraCaptionBar` nav guard.
- **v4.7.0 UX, Visual Craft & Native Desktop Remediation:** Eliminated `isl-*` auto-island label leaks with unified `.aether-group-card` + `Ungroup` menu; unified full-width `38px` `AuraCaptionBar` (`NavigationCluster`, pinned extensions, Sidebar toggle, Browser Menu, uniform `h-7` / `strokeWidth={1.75}`, `font-sans` tunnel pill); fixed active-tab elevation (`--aether-tonal-tile`), `--aether-sidebar-bg`, Paper/Light elevation & sepia shadows, `rose-pine`/`forest` native accents, Windows ClearType rendering, 11-theme WCAG AA/AAA (`--aether-text-hibernated`, `--aether-text-protocol`, `--aether-warning-dot`, polarity-aware `--aether-group-*`); fixed bookmark/search `SiteFavicon`s, Quick Links squircles + focus-existing-tab + inline edit/reorder, optical Omnibox centering + idle actions, footer/zero-idle info toasts, 8-locale parity (`2,227` keys), Settings IA, Onboarding coherence, dynamic shortcuts + Vault `Ctrl+K`, `tabSelectorStore` selector isolation, eager primary chrome, 60fps CSS-var rail resize, canonical `<Button>`/`<Menu>`/`<ChromeIcon>` primitives, modular CSS partials, `chrome:ready` reveal gate + pre-paint `tabLayout`, Win11 `22621` Mica gate/default, `PerMonitorV2` manifest, `HTMAXBUTTON` `WM_NC*` hover sync, framed `CreateRoundRectRgn` + maximized MPO fast-path, and `event:tab-patch` delta IPC.
- **Wave 1–3 v4.6.2 Hardening, Parity & UX Upgrades:** Fixed `MONITORINFO.cbSize`, multi-window primary close `session.json` overwrite, isolated per-modal `ChromeErrorBoundary` regions, adaptive Vault/theme-schedule ticker sleep, `BoundedBgPool` background work routing, pre-overwrite Vault v2/v4 sync validation + `.pre-sync.bak` ACLs, Worker/sync-server pre-auth IP rate limits & compaction race protection, `ipc_tunnel` credential redaction, fail-closed workspace lanes, pinned `hFile` PT verification, `ipc_router` `ZeroizeArgsGuard`, `ICoreWebView2_18` fail-closed gate, `ax_tree` `safeValue` redaction, `skills` runtime enforcement, `aether_tidy_tabs(apply=true)` `DeleteResource` + `ReadOnly` checks, `firewall` NFKC/balanced beacons, persisted `ai_key_origins.json`, 256-bit autofill tickets, `atomic_io` pre-rename ACLs, calm 3-card NTP default, localized `StartupSection` capability badges, `ShortcutsSection` Reset All modal, `HistoryPage` undo delete, `ControlCenterPill` WCAG 1.4.1 labels, `AiPanelToolStrip` 2-row strip, `de.ts` German fixes, and 118+ pruned dead i18n keys across 8 locales (`2,213` keys per locale).
- **macOS / iOS / iPadOS / Android:** Not yet supported.
- **Extensions (WebView2 API Limits):** MV3 extensions install via WebView2 `AddBrowserExtension` with real **CRX2/CRX3 cryptographic signature verification** (`RSA-SHA256`, `ECDSA P-256`, `Ed25519` + `SignedData.crx_id` match) and zip-slip-safe unpacking (`64 MB` / `2,048` files). Due to WebView2 runtime limits, there is **no 1-click Chrome Web Store install/auto-update**, **no `chrome.action` popups**, **no `chrome.sidePanel`**, and **no MV2 opt-in policy on WebView2**.
- **Code Signing:** Commercial Windows Authenticode signing (`WINDOWS_SIGN_PFX`) requires an external certificate; unsigned builds report `authenticodeSigned: false` in `security:get-audit`. Ed25519 release signature verification (`ed25519-dalek::verify_strict`) is built in (`require-release-signing` feature).

---

## Cargo Workspace (14 Active Crates + 1 Excluded)

```text
aether-browser/
├── Cargo.toml                           # Workspace root (v4.7.1, 14 active members + 1 excluded)
├── LICENSE                              # MIT License
├── crates/
│   ├── aether-core/                     # Models, debounced atomic storage, DPAPI/NTFS ACLs, multi-tier E2EE sync (incl. X25519 relay_v2), optional `extensions_pkg` feature, hibernation, importer, layout, net/SSRF, omnibox, DXGI/PDH telemetry
│   ├── aether-shield/                   # 2 adblock::Engine instances (content_engine + malware_engine) + tracker/annoyance rule hashes, CNAME uncloaking, BounceTracker, built-in-only scriptlets, updater
│   ├── aether-vault/                    # Vault v4: Passwords, TOTP, Cards, Addresses, Passkeys (ES256/EdDSA), SSH Keys (Ed25519/P-256), Workspace API/Env Secrets, scrypt, AES-256-GCM+AAD, HMAC-SHA256
│   ├── aether-tunnel/                   # DoH (DohConnPool), Fast-DPI SNI split, Arti Tor (arti-client 0.49, default `tor` feature), custom upstream proxy, WorkspaceLaneRouter, SSRF defense
│   ├── aether-app/                      # Primary Windows binary (`aether-browser.exe`, features: `default`, `require-release-signing`), WebView2 COM hooks, CRX2/CRX3 verify, MCP Named Pipe bridge, PWA launcher, Windows Hello v2, updater
│   ├── aether-shell-native/             # Lean Win32 DWM Mica/Acrylic/Rounded Corners, WM_NCHITTEST / Snap Layouts, theme tokens & multi-pane split-bounds solver
│   ├── aether-platform/                 # Pure-Rust, zero-OS-dependency platform trait contracts, DTOs & mocks
│   ├── aether-platform-win/             # Windows 11 implementation of aether-platform (Mica DWM, DPAPI+DACL, EcoQoS/WorkingSet, PrivateWorkingSetSize/DXGI)
│   ├── aether-platform-linux/           # Experimental Linux implementation of aether-platform (procfs/PSI/DRM-fdinfo, systemd scope, POSIX/oo7, Wayland/X11)
│   ├── aether-engine-api/               # Canonical BrowserEngineBackend trait, extension host traits & Widevine VMP CompositeEngineRouter
│   ├── aether-engine-cef/               # Experimental CEF Chrome Runtime backend (optional `cef-native` feature)
│   ├── aether-pilot/                    # Dual-posture PilotSlot, 4-layer Firewall, agent_loop, skills, expeditions/WorkCanvas, rag, policy, scheduler, mcp, tidy_boost
│   ├── aether-sync-server/              # Self-hosted zero-knowledge E2EE Sync v2 & zero-knowledge X25519 pairing relay (opaque room capability token)
│   ├── aether-cli/                      # Standalone `aether` CLI & policy-gated JSON-RPC 2.0 stdio MCP server (9 tools, live Named Pipe bridge + offline `--state`)
│   └── aether-chrome-gpui/              # [EXCLUDED from default workspace, edition 2024] Standalone experimental GPUI chrome prototype
├── workers/sync-relay/                  # Cloudflare Workers + R2 + D1 Sync v2 relay (requires SYNC_HMAC_PEPPER fail-closed secret)
├── installer/linux/                     # Experimental AppImage build script, Flatpak manifest, desktop & metainfo files
├── fuzz/                                # 8 cargo-fuzz / libFuzzer targets (net_ssrf, omnibox, shield_threat, vault_envelope, sync_http_proto, webdav_hrefs, sync_delta_checkpoint, pilot_parsers)
├── scripts/                             # ui-e2e-gate.ps1 & sign-release-ed25519.mjs
├── src/                                 # Shared TS/IPC contracts + React 19 + Vite 6 + Tailwind Chrome UI (8 locales)
├── tests/                               # 72 Vitest test files (incl. v462-10of10-closure.test.tsx; 2 build-audit tests opt-in via test:build)
└── docs/                                # PRD, Architecture, Security, Performance & milestone PRDs
```

---

## Prerequisites & Build Commands

- **Windows 10 / 11 (`x64`)** with **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11).
- **Rust:** `rustup` / `cargo` with `stable-x86_64-pc-windows-msvc` and Visual Studio Build Tools + Windows 10/11 SDK.
- **Node.js & pnpm:** Node.js v22+ and `pnpm` v10+.

```powershell
# 1. Install frontend dependencies & build embedded Chrome UI (out/renderer/)
pnpm install
pnpm build:renderer

# 2. Typecheck & run Vitest (72 files incl. v462-10of10-closure.test.tsx; 2 build-audit skipped opt-in via test:build)
pnpm run typecheck
pnpm test

# 3. Format, strict Clippy & Rust workspace tests (14 active crates)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 4. Build & run the Windows release executable
cargo build --release
.\target\release\aether-browser.exe

# Optional: mandatory Ed25519 release signature verification
cargo build --release --features aether-app/require-release-signing

# Optional: standalone `aether` CLI / MCP server (live bridge auto-discovery or --state)
cargo run -p aether-cli -- mcp-serve
```

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+T` / `Ctrl+N` / `Ctrl+W` | New tab / New window / Close active tab |
| `Ctrl+Shift+T` / `Ctrl+Shift+N` | Reopen closed tab / New Private tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / Previous tab |
| `Ctrl+1` – `Ctrl+9` | Switch to tab by position (`Ctrl+9` = last tab) |
| `Ctrl+M` | Mute / Unmute active tab |
| `Ctrl+Shift+A` / `Ctrl+Shift+Y` | Search tabs / Visual Tab Switcher |
| `Ctrl+Shift+E` | Hibernate inactive tabs |
| `Ctrl+L` / `Alt+D` / `F6` | Focus Omnibox |
| `Ctrl+E` | Focus Web Search in Omnibox |
| `Ctrl+Shift+C` | Copy Clean URL (tracking parameters stripped) |
| `Ctrl+K` / `Ctrl+Shift+P` | Command Palette |
| `Ctrl+F` / `Ctrl+G` / `Ctrl+Shift+G` | Find in Page / Next / Previous |
| `Ctrl+\` | Toggle Split View |
| `Ctrl+B` / `Ctrl+Shift+B` | Toggle Right Sidebar / Bookmarks Bar |
| `Alt+Shift+V` / `Alt+Z` | Horizontal/Vertical tabs / Zen Mode |
| `Ctrl+Alt+R` | Toggle Reader Mode (with Read Aloud TTS) |
| `Ctrl+Shift+U` / `Ctrl+Shift+S` | Aether Shield Popover / Page Snapshot |
| `Ctrl+D` / `Ctrl+Shift+O` / `Ctrl+H` / `Ctrl+J` | Bookmark / Bookmarks / History / Downloads |
| `Ctrl+,` / `Ctrl+Shift+Delete` | Settings / Clear Browsing Data |
| `Ctrl+R` / `Ctrl+Shift+R` | Reload / Hard reload |
| `Alt+Left` / `Alt+Right` / `Alt+Home` | Back / Forward / Home |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom In / Out / Reset |
| `Ctrl+P` / `Ctrl+U` | Print / View Page Source |
| `F11` / `F12` / `Escape` | Fullscreen / DevTools toggle / Dismiss overlay or stop |

---

## Documentation

- [Product Requirements Document (PRD)](docs/PRD.md) — `v4.7.1` product specification, feature matrix, and honest scope boundaries.
- [System Architecture](docs/ARCHITECTURE.md) — Unified WebView2 `SharedTabEnvManager`, 14-crate workspace architecture, IPC domains, multi-tier Sync v2, Vault v4, Pilot & Named Pipe MCP Bridge, and persistence schemas.
- [Security Architecture & Threat Model](docs/SECURITY.md) — STRIDE model, 4-layer Chrome isolation, 2-engine Shield + CNAME uncloaking + `BounceTracker`, Vault v4, CRX2/CRX3 signature verification, `aether-tunnel`, `PromptInjectionFirewall`, and `8` fuzz targets.
- [AI Architecture & Roadmap (Faz 1–4)](docs/AI-ARCHITECTURE-ROADMAP.md) — Shipped Faz 1–4 AI architecture, security boundaries, crate/module mapping, and IPC contracts.
- [Performance Optimization Blueprint](docs/PERFORMANCE.md) — Historical Windows 11 single-engine profiling and resource governance blueprint.
