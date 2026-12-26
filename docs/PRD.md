# Aether Browser — Product Requirements Document (PRD)

**Version:** 4.6.2  
**Status:** Implemented & Verified (v4.6.2 Wave 1–3 Hardened)  
**Primary Platform:** Windows 10 / 11 (`x64`, `stable-x86_64-pc-windows-msvc`)  
**Experimental / Excluded Targets:** Linux (`aether-platform-linux` skeleton, `linux-ci.yml`, `installer/linux/` CLI AppImage/Flatpak) · CEF backend (`aether-engine-cef` standalone stub crate, not wired into `aether-app`) · `aether-chrome-gpui` (edition 2024, excluded from workspace)  
**Runtime Stack:** Native Rust (`tao` + `http = "1"` + `webview2-com` + `aether-shell-native` + `adblock-rust` + `arti-client 0.49` + `x25519-dalek` + `ed25519-dalek` + `p256` + `rsa` [optional `extensions-pkg`]) · Unified System WebView2 (`SharedTabEnvManager`) · React 19 + TypeScript + Pure Vite 6 + Tailwind

---

## 1. Executive Summary

**Aether Browser (`v4.6.2`)** is a privacy-focused, low-overhead native desktop web browser engineered for:
- **Zero Electron / Node.js Host:** Pure compiled Rust (`aether-browser.exe`) driving a unified WebView2 engine (`SharedTabEnvManager`) and lean Win32 DWM Mica/Acrylic/`WM_NCHITTEST`/multi-pane split-bounds crate (`aether-shell-native`).
- **Privacy & Network Shielding:** Dual-engine `adblock-rust` (`content_engine` + `malware_engine`) with `tracker_rule_hashes` and `annoyance_rule_hashes`, live filter list updater (including AdGuard Turkish), **CNAME uncloaking**, and **Bounce-tracking defense**.
- **Built-In Tunnel & Per-Workspace Routing:** `aether-tunnel` (DoH, Fast-DPI TLS SNI splitting, embedded Arti Tor via `arti-client 0.49` with bridges/exit country/circuit rotation/`.onion` gated to Tor mode, custom upstream proxy) and **`WorkspaceLaneRouter`**.
- **Pure-Rust Vault v4 & Windows Hello:** Encrypted Passwords, TOTP, Payment Cards, Addresses, **Passkeys (`ES256`/`EdDSA`)**, **SSH Keys (`Ed25519`/`P-256`)**, and **Workspace API/Env Secrets**, with TPM-CNG Windows Hello (DPAPI fallback).
- **Multi-Tier Zero-Knowledge E2EE Sync:** Local `.aethersync` bundles, **Tier 1 Sync v2 Relay** (self-hostable `aether-sync-server` & Cloudflare Workers + R2/D1 `workers/sync-relay` requiring `SYNC_HMAC_PEPPER`), **Tier 2 BYOC** (`ByocFsTransport` & **`ByocWebDavTransport`**), and **Tier 3 BYOS HTTPS**.
- **Dual-Posture AI Pilot (Faz 1–4) & Live MCP Bridge:** `PilotSlot` (`Pure` zero-alloc/zero-thread/zero-pipe/zero-mic, `Assist`, `Pilot`), 4-layer `PromptInjectionFirewall`, multi-tab spotlighted context + `MemoryStore` + `@ai`/`/ai` + selection rewrite (Faz 1), native tool-calling ReAct Pilot loop with live TOCTOU (Faz 2), isolated `Aether Work` (`aether://work`), declarative `Skills`, and local-gated multimodal Vision (Faz 3), offline `HybridRagIndex`, opt-in local Whisper voice (zero cloud audio upload), `UnifiedActionPolicy`, and bounded scheduled tasks (Faz 4), plus authenticated local Named Pipe **MCP bridge** (`aether-cli`, **9 MCP tools** + offline `--state`).

---

## 2. Workspace & Verification Baseline (`v4.6.2`)

| Metric | Verified Status (`v4.6.2`) |
| :--- | :--- |
| **Cargo Workspace Crates** | **14 active workspace crates** + **1 excluded** (`aether-chrome-gpui`, edition 2024) |
| **Rust Workspace (`cargo test --workspace`)** | Clean `check`, `clippy --all-targets -- -D warnings`, and `cargo test --workspace` (`1,163` passed, `0` failed, `3` ignored live-WebView2 tests) |
| **Frontend Test Suite (`pnpm run test` / `test:build`)** | **72** Vitest files (`580` passed, `0` failed, `2` opt-in build-audit skips, `0` `act(...)` warnings) · **`test:build`: `3/3`** |
| **Sync-Relay Worker (`sync_relay.test.mjs`)** | **`19/19` passed** — pre-auth IP rate limits, compaction race & grace delete checks verified |
| **Static Checks** | `pnpm run tokens:check` (both `layout/mod.rs` & `theme/tokens.rs`), AST-backed `pnpm run lint` (`435` files checked, `BASELINE_CAPS` `0/0`, `border-[var(--aether-*)]`: `0`, `bg-[var(--aether-tonal-*)]`: `0`), `pnpm run build` (`0` warnings — `index-CCgsD_Q5.js` `498.35 kB` / `141.43 kB` gzip, `icons-vendor-DDzDAjf1.js` `78.63 kB` / `14.95 kB` gzip, `react-vendor-Bi39gKLN.js` `223.62 kB` / `69.42 kB` gzip, `index-ClOB4VYn.css` `158.95 kB` / `24.39 kB` gzip), `pnpm run typecheck` (all 4 tsconfigs) |
| **Fuzzing Targets (`fuzz/`)** | `8` `cargo-fuzz` / libFuzzer targets + `fuzz/Cargo.lock` (`543` packages; `fuzz_net_ssrf`, `fuzz_omnibox`, `fuzz_shield_threat`, `fuzz_vault_envelope`, `fuzz_sync_http_proto`, `fuzz_webdav_hrefs`, `fuzz_sync_delta_checkpoint`, `fuzz_pilot_parsers`) |
| **Localization (`src/renderer/src/i18n/locales/`)** | **8 locales** (`en`, `tr`, `de`, `fr`, `es`, `ar`, `he`, `fa`, **`2,213` keys** each) verified by `tests/i18n-parity.test.ts` |

*(For historical Windows 11 single-engine profiling methodology and resource governance notes, see [PERFORMANCE.md](PERFORMANCE.md).)*

---

## 3. Complete Feature Matrix (`v4.6.2`)

### 3.1 Core Shell, Tabs, Workspaces & PWA
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **Unified WebView2 Shell (`SharedTabEnvManager`)** | Shipped | Single `direct_env` hosting `chrome_webview` (`SetProfileName("aether-chrome")`, `aether-chrome://` scheme only on `direct_env`) + workspace web tabs; lazy `tunneled_env` instantiated only when needed. Chrome UI is React 19 + Vite 6 + Tailwind; Win32 DWM Mica/Acrylic/Corners/`WM_NCHITTEST`/split bounds live in `aether-shell-native`. |
| **Horizontal/Vertical Tabs, Groups, Islands & Split View** | Shipped | Horizontal & vertical tab layouts (`Alt+Shift+V`), Tab Groups, Auto Tab Islands, Pinned Tabs, Split View (`Ctrl+\`, ratio `0.20–0.80`), Visual Tab Switcher (`Ctrl+Shift+Y`) with `CapturePreview` thumbnail LRU (`24-entry / 6 MB`), and docked right `SidebarAppWebView` (`260..=640 px`). |
| **Two-Tier Suspension, EcoQoS & GX+ Limiters** | Shipped | `TrySuspend()` (`Balanced: 30 s`, `Eco: 10 s`, `Ultra-Eco: 5 s`), Tier 2 full hibernation (**0 MB** renderer RAM), `Condvar` ticker, Windows EcoQoS, Job Object CPU cap, PID-filtered RAM limiter, and CDP network throttling. |
| **Workspace Hardening & Fail-Closed Lock** | Shipped | Strict fail-closed biometric workspace unlock (`bypassForTest` gated behind `#[cfg(test)]` only; Vault master-password fallback when OS Hello is unavailable). Per-workspace `externalAgentPolicy` CRUD (`blocked`, `read-only`, `interactive-with-checkpoints`, `autonomous-localhost`; forced `blocked` on private spaces). |
| **`SpaceRouteBehavior::Ask` & Glance Overlay** | Shipped | Emits `event:space-route-prompt` and renders a cutout-tracked confirmation card (`Switch Space` / `Stay Here`). Hardened `GlanceOverlay.tsx` supports promote-to-tab, promote-to-split, clean-URL copy, and HTTPS/warning indicators. |
| **Standalone PWA Launcher** | Shipped | Creates/removes Windows Start Menu `.lnk` shortcuts (`IShellLinkW` + `IPersistFile`, `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Aether Apps\`; `.desktop` fallback on non-Windows) and launches standalone windows via `--app`, `--pwa`, and `--workspace`. |
| **Onboarding, Importer & 8-Locale UI** | Shipped | 3-step `OnboardingModal.tsx`, OS language detection (`GetUserDefaultUILanguage`), 8 locales with parity test, and multi-profile Chromium/Firefox importer (+ CSV passwords). |

### 3.2 Shield, Privacy, Tunnel & Vault v4
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **2-Engine `adblock-rust` Shield + Rule Hashes** | Shipped | `content_engine` + `malware_engine` with `tracker_rule_hashes` and `annoyance_rule_hashes`, single-pass fast evaluator, `$redirect` surrogates, warm binary snapshot cache, off-thread recompilation, and live updater (incl. **AdGuard Turkish**, `15 MiB` cap, ETag/304). |
| **CNAME Uncloaking** | Shipped | Bounded TTL `CnameCache` (`2,048` entries, `300 s` TTL / `60 s` error backoff) + non-blocking `"aether-cname-doh"` DoH worker; blocks matched cloaked requests (`204`) and strips outgoing `Cookie` headers on cloaked cookie hosts (WebView2 response headers are read-only for `Set-Cookie`). |
| **Bounce-Tracking Defense** | Shipped | `BounceTracker` detects automated `< 2000 ms` redirect chains lacking user gestures and purges due origins via CDP storage clear / pending burns; exposes `security:{get-bounce-status,purge-bounce-trackers,add-bounce-protected-origin,remove-bounce-protected-origin}`. |
| **Anti-FP, SmartScreen & Tracking Prevention** | Shipped | Built-in-only scriptlets (`TRUSTED_SCRIPTLET_PERMISSION` stripped from remote/custom lists), zero page-visible `window.__aether*` globals, `Sec-GPC: 1`, SmartScreen default-on for web tabs, real WebView2 Tracking Prevention (`STRICT`/`BALANCED`/`NONE`), and RFC 3492 IDN guard. |
| **Aether Tunnel & `WorkspaceLaneRouter`** | Shipped | Lazy 0-thread startup, DoH (`DohConnPool`), Fast-DPI TLS SNI splitting, embedded Arti Tor (`arti-client 0.49`, default `tor` feature, bridges, exit country, circuit rotation, `.onion` v3 gated to Tor mode), custom upstream proxy, and wired per-workspace `WorkspaceLaneRouter` (`tunnel:{get,set,remove}-workspace-lane*`). |
| **Vault v4 & Windows Hello v2** | Shipped | `scrypt` (`log_n = 17` prod / `12` test), AES-256-GCM + domain-separated AAD, HMAC-SHA256, `zeroize`: Passwords (closed Shadow-DOM autofill), TOTP, Payment Cards, Addresses, **Passkeys (`ES256`/`EdDSA`)**, **SSH Keys (`Ed25519`/`P-256` generate/import/sign)**, and **Workspace API/Env Secrets** (`.env` export). TPM-CNG Windows Hello with DPAPI fallback & CredUI `EqualSid`. |
| **Multi-Tier Zero-Knowledge E2EE Sync** | Shipped | Local `.aethersync` bundles · **Tier 1 Sync v2 Relay** (`aether-sync-server` & Cloudflare Workers + R2/D1 `workers/sync-relay` requiring `SYNC_HMAC_PEPPER`; **ephemeral X25519 DH + client-only 80-bit `pairing_secret`** pairing authenticated via opaque `roomToken` / `X-Pairing-Token`, paginated delta push/pull, safe `X-Compacted-Through-Seq` checkpoint ETag CAS, broadcast-preserving Send-Tab inbox) · **Tier 2 BYOC** (`ByocFsTransport` & **`ByocWebDavTransport`** with DPAPI-sealed auth) · **Tier 3 BYOS HTTPS** (`ETag`/`If-Match` + SSRF DNS pinning) · DPAPI-sealed `sync_v2_byoc.json` + Panic Burn wipe. |
| **CRX2/CRX3-Verified MV3 Extensions** | Shipped | Shared **`aether_core::extensions_pkg`** zip-slip-safe extractor (`64 MB` / `2,048` files) + real **CRX2/CRX3 cryptographic signature verification** (`RSA-SHA256`, `ECDSA P-256`, `Ed25519`, multi-proof `any()` match on `SignedData.crx_id`) + WebView2 `AddBrowserExtension`. |

### 3.3 Aether Pilot, AI & Local MCP Bridge
| Feature | Status | Implementation Detail |
| :--- | :--- | :--- |
| **Dual-Posture `PilotSlot`** | Shipped | `Pure` (zero heap allocations, zero background threads, zero pipes/sockets, zero RAG memory, zero mic handles), `Assist`, and `Pilot` modes with full teardown on downgrade (`cancel_all_work_expeditions`, `scheduler.stop_all`, `rag.clear`, `shutdown_voice_on_pure`, `mcp_bridge` stop). |
| **Faz 1 — Context, Memory & Inline AI** | Shipped | Multi-tab `@tab` spotlighted DOM context, `MemoryStore` CRUD + selective prompt injection (`pilot_memory.json`), `ai:rewrite-selection`, Omnibox `@ai` / `/ai`, and gated WebView2 context-menu AI actions (`event:ai-inline-action`). |
| **Faz 2 — ReAct Tool-Calling Pilot Loop** | Shipped | Multi-provider native tool-calling (`agent_loop.rs`, `pilot_runner.rs`) with bounded step budget, `TaintTracker` checks, `PilotRunTimeline.tsx`, and live `build_verify_handle_script` `dom_node_hash` TOCTOU verification on `CheckpointModal` approvals. |
| **Faz 3 — `Aether Work`, Skills & Vision** | Shipped | Isolated `ws-pilot-*` multi-tab research expeditions + cited comparison matrix (`aether://work`, GFM Markdown export), declarative `pilot_skills.json` (`skills.rs`, `AiSkillsDrawer.tsx`), and zero-disk-write CDP viewport screenshot Q&A (`cdp/capture.rs`, Layer-2 local-only gated for private/forgetful/strict tabs). |
| **Faz 4 — Local Hybrid RAG, Voice, Policy & Scheduler** | Shipped & CI-verified | Offline Okapi BM25 + 64-dim `i8` vector + RRF RAG (`rag.rs`, `rag_manager.rs`, `AiRagCitationsDrawer.tsx`) excluding private/forgetful/strict tabs; opt-in local Whisper (`voice_local.rs`, `AiVoiceIndicator.tsx`, zero cloud audio upload); `UnifiedActionPolicy` (`policy.rs`); and `BoundedScheduler` (`scheduler.rs`, `task_scheduler.rs`, `AiPhase4Card.tsx`) auto-pausing headless Tier 2/3 actions for HITL checkpoint. |
| **4-Layer `PromptInjectionFirewall`** | Shipped | Nonce-tagged `<untrusted_web_data>` isolation, local-only LLM gating for private/forgetful/`strict_isolation` spaces, session taint tracking, and hidden Unicode/bidi/beacon stripping. |
| **Live Perception, Checkpoints, Memory & Boosts** | Shipped | Live DOM → `SanitizedAxTree` extractor (Shadow DOM, password redaction, `dom_node_hash`), HMAC-SHA256 `CheckpointAuthority` (real approval modal, no dummy self-grant), persisted `pilot_memory.json`, AI-backed `generate-boost` (with deterministic fallback), and real `apply=true` `tidy_tabs`. |
| **Authenticated Local Named Pipe MCP Bridge** | Shipped | `\\.\pipe\aether-mcp-<16hex>` (user-only DACL, `PIPE_REJECT_REMOTE_CLIENTS`) + owner-only `mcp-bridge.json` CSPRNG bearer token; `aether-cli` exposes **9 MCP tools** (`tabs_list`, `open_url`, `read_ax_tree`, `tidy_tabs`, `space_route_test`, `screenshot`, `navigate`, `click`, `type`) + offline `--state` fallback. |
| **Streaming AI & Translation** | Shipped | `ai:chat-stream` + `ai:cancel` (Local Ollama or BYOK with DPAPI `aiApiKey`), page summarization, and in-place translation with external-translation privacy notice. |

---

## 4. Explicit Scope Boundaries & Platform Honesty

1. **Primary Target — Windows 10 / 11 `x64`:** All native shell, WebView2, DPAPI/TPM-CNG, EcoQoS, Job Object, DXGI/PDH, `.lnk` PWA, and Named Pipe MCP features target Windows 10/11 `x64`.
2. **Linux, CEF & GPUI — Experimental / Excluded:** `aether-platform-linux` (skeleton verified in `.github/workflows/linux-ci.yml` alongside 11 other Linux-portable crates), `installer/linux/` (CLI AppImage/Flatpak packaging), and `aether-engine-cef` (standalone experimental stub crate, **not** a dependency or Cargo feature of `aether-app`; `aether-app` defines only `default` and `require-release-signing`). `aether-chrome-gpui` (`edition = "2024"`) is excluded from the default Cargo workspace.
3. **macOS / iOS / iPadOS / Android:** Not yet supported.
4. **Extensions (WebView2 API Limits):** MV3 extensions support verified CRX2/CRX3/ZIP local install and WebView2 `AddBrowserExtension`, but WebView2 does **not** provide 1-click Chrome Web Store installs/updates, `chrome.action` popups, `chrome.sidePanel`, or MV2 opt-in policy.
5. **Authenticode Code Signing:** Commercial Windows Authenticode signing (`WINDOWS_SIGN_PFX`) is an external release credential; unsigned builds report `authenticodeSigned: false` in `security:get-audit`. Elevated updater signer thumbprint pinning + `FILE_SHARE_READ` TOCTOU checks and Ed25519 manifest signature verification (`ed25519-dalek::verify_strict`) are built in.
6. **Sync Pairing Protocol:** Tier 1 Sync v2 relay pairing performs zero-knowledge **ephemeral X25519 Diffie-Hellman** authenticated by a client-only 80-bit `pairing_secret` and opaque CSPRNG `roomToken` (`X-Pairing-Token`); the relay never sees `pairing_secret` or plaintext `root_key_b64`. Offline pairing requires a full 256-bit recovery secret or `>= 12`-char passphrase (6-char codes are rejected).

---

## 5. Milestone History

| Milestone | Summary | Status |
| :--- | :--- | :--- |
| **v1.0 (Purged)** | Legacy Electron + TypeScript prototype; completely removed. | Purged |
| **v2.x** | Native Rust + WebView2 host (`aether-core`, `aether-shield`, `aether-vault`, `aether-tunnel`, `aether-app`), Vite React UI, GX+ limiters, BYOS sync, Windows Hello. | Superseded |
| **v3.x – v4.4.0** | Unified `SharedTabEnvManager`, lean `aether-shell-native`, platform & engine API crates, `aether-pilot`, `aether-sync-server`, `workers/sync-relay`, `aether-cli`, Vault v4 records, 8 locales. | Superseded |
| **Faz 1–3 AI Upgrades (`87d6c48`)** | Shipped multi-tab spotlighted AI, Memory CRUD, `@ai`/`/ai`, `ai:rewrite-selection`, ReAct tool-calling Pilot loop with live TOCTOU, `Aether Work` (`aether://work`), declarative Skills, and Layer-2-gated multimodal Vision. | **Shipped (`848` Rust + `476` Vitest across `61` files)** |
| **Faz 4 AI Upgrades** | Added offline `HybridRagIndex` (BM25 + `i8` vectors + RRF), opt-in local Whisper (`voice_local.rs`, zero cloud audio upload), `UnifiedActionPolicy` wired across Pilot, Skills, Scheduled Tasks & MCP, `BoundedScheduler` with headless HITL auto-pause, `AiPhase4Card`, `AiRagCitationsDrawer`, `AiVoiceIndicator`, 8-locale i18n, and docs alignment. | **Shipped & CI-verified** |
