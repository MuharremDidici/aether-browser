# Aether Browser — Security Architecture & Threat Model

**Version:** 4.6.0  
**Scope:** Rust Memory Safety, `SharedTabEnvManager` 4-Layer Chrome Isolation, STRIDE Threat Model, 2-Engine `adblock-rust` + CNAME Uncloaking (proxy-skip & SSRF pinning) + `BounceTracker`, `aether-tunnel` (`tor_ephemeral_private: true` default) + `WorkspaceLaneRouter`, Vault v4 (`device-seamless` tradeoffs, `vault.lockout.json` local deletion limit, `http://` autofill restriction) + Windows Hello v2, Multi-Tier E2EE Sync (required pairing code, atomic lockout, versioned R2-CAS, `SYNC_HMAC_PEPPER` fail-closed), CRX2/CRX3 Cryptographic Signature Verification, Boost CSS `image-set` Sanitization, 4-Layer `PromptInjectionFirewall`, Whisper SHA-256 Pinning, True 256-bit `OsRng` Tokens & Zero `window.__aether*` Globals, External Protocol Allowlist, Authenticated Named Pipe MCP Bridge, Default-Off Ed25519/Authenticode Signing, Fail-Closed Workspace Unlock, and Fuzzing

---

## 1. Security Philosophy & Trust Boundaries

Aether enforces **Zero-Trust Web Content** using Rust's compile-time memory safety and OS-level WebView2 AppContainer sandboxing, with zero Electron/Node.js exposure.

Four trust boundaries protect users:
1. **Boundary A (Untrusted Web → OS WebView2 AppContainer & `SharedTabEnvManager`):** Every web tab runs inside an OS-sandboxed WebView2 renderer configured with `SetProfileName` per workspace (or `SetIsInPrivateModeEnabled`). Untrusted web tabs **never** receive the `chrome_webview` JSON-RPC `window.ipc` handler. The narrow web-tab `WebMessage` bridge (`webview2_hooks/ipc_bridge/`) generates **three separate true 256-bit `OsRng` tokens** (`inbound_auth`, `outbound_nonce` emitted as `__aetherOutToken`, and `zapper_stop_nonce` used strictly for teardown `CustomEvent`s; all zeroized on teardown) so inbound auth is never exposed to page scripts or DOM events. Scriptlets, closed Shadow-DOM autofill, Find-in-Page (`__aetherFind` removed), and AX tree extraction (`Symbol.for('aether.ax.v1')` removed) store internal handles under random non-enumerable per-session keys with **zero `window.__aether*` globals**.
2. **Boundary B (`chrome_webview` `aether-chrome://localhost` → Rust Host):** Chrome UI assets are compiled into `aether-browser.exe` via `rust-embed` (`assets.rs`) and served strictly on `aether-chrome://localhost` inside `SharedTabEnvManager` `direct_env` (`SetProfileName("aether-chrome")`), rejecting other hosts and path traversal with strict CSP (`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none';`) and `X-Content-Type-Options: nosniff`.
3. **Boundary C (Network, Navigation & AI/Agent Edge → `aether-shield`, `aether-tunnel`, `aether-pilot`):** All navigations, popups, permissions, TLS errors, and resource requests pass through `webview2_hooks/` and `aether-shield` before bytes or unsafe schemes proceed. Outbound traffic honors `aether-tunnel` + `WorkspaceLaneRouter` (`.onion` strictly gated to `TunnelMode::Tor`). External AI and local MCP requests pass through `PromptInjectionFirewall`, `ExternalAgentPolicy`, and HMAC-SHA256 `CheckpointAuthority`.
4. **Boundary D (Host → Disk, TPM/DPAPI, NTFS DACLs, Extensions & Local Named Pipe):** `StorageManager::try_new` acquires `profile.lock` and enforces protected NTFS user-only DACLs (`harden_path_user_only_acl`) on the profile directory and sensitive files (`vault.enc.json`, `vault.hello.json`, lockout/pepper files, `pilot_memory.json`, `mcp-bridge.json`, single-instance pipe). Extensions verify CRX2/CRX3 cryptographic signatures before unpacking/loading.

---

## 2. STRIDE Threat Model

| Category | Threat Scenario | Concrete Mitigation (`v4.6.0`) |
| :--- | :--- | :--- |
| **Spoofing** | Malicious site invokes host IPC, spoofs autofill UI, probes `window.__aether*` / `Symbol.for('aether.ax.v1')`, registers IDN homographs, or hijacks local proxy / MCP pipe. | Web tabs never attach `expose_window_ipc` / `should_dispatch_chrome_ipc`. Tab bridge separates true 256-bit `OsRng` `inbound_auth`, `outbound_nonce` (`__aetherOutToken`), and `zapper_stop_nonce`. Scriptlets, autofill, Find-in-Page, and AX tree leave **zero `window.__aether*` globals** (`__aetherFind` and `Symbol.for('aether.ax.v1')` replaced with random non-enumerable per-session keys). RFC 3492 punycode + mixed-script/brand homograph checks. `aether-tunnel` enforces `subtle::ConstantTimeEq` Basic `Proxy-Authorization` (`407` + rate limit) and gates `BasicAuthenticationRequested` on both `uri_matches_local_proxy` and `auth_realm`. Named Pipe MCP bridge uses constant-time true 256-bit `OsRng` bearer auth (`-32001` on bad/missing token). |
| **Tampering** | MITM downgrade, forged updates/TOCTOU, tampered Vault/lockout files, Boost CSS `image-set` exfiltration, malicious CRX extensions, zip-slip, remote scriptlet injection, tampered Whisper weights, or DOM TOCTOU clicks. | HTTPS-Only upgrades, fail-closed DoH (`DohConnPool`), scoped `TEMP_CERT_BYPASSES`. Updater enforces `FILE_SHARE_READ` single-handle checks, `SHA256SUMS.txt`, and `ed25519-dalek::verify_strict` (default-off; opt-in via `require-release-signing`). Vault v4 binds domain-separated AAD + whole-vault HMAC-SHA256; `vault.lockout.json` MAC binds to DPAPI-sealed pepper + vault header tag (local file deletion limit noted in §4). Boost CSS sanitizer (`boost_css.rs`) strips `image-set(...)` / `-webkit-image-set(...)` vectors. Whisper GGML downloads verify `PINNED_MODEL_SHA256`. Extensions run zip-slip-safe unpacking (`64 MB` / `2,048` files) + **CRX2/CRX3 cryptographic signature verification** (`RSA-SHA256`, `ECDSA P-256`, `Ed25519` + `SignedData.crx_id` match). Remote/custom filter lists strip `TRUSTED_SCRIPTLET_PERMISSION`. MCP `click`/`type` verify `dom_node_hash` before acting. |
| **Repudiation / Unauthorized Execution** | Unsafe URI schemes (`javascript:`, `file:`, `vbscript:`, `ms-word:`, `dav:`, `rdp:`, `ssh:`, `ms-msdt:`, `search-ms:`), bypassed workspace lock, silent agent mutation, unauthorized OS user on CredUI/pipe, or `.onion` outside Tor. | Strict **external protocol allowlist** (`is_allowed_external_scheme`: `mailto`, `tel`, `sms`, `webcal`, `zoommtg`, `zoomus`, `msteams`, `slack`, `discord`, `spotify`, `vscode`, `steam`, `tg`, `whatsapp`, `signal`, `facetime`; Office/WebDAV/remote-shell/OS-abuse schemes blocked by default), `.onion` strictly gated to `TunnelMode::Tor`, download URL allowlist + MOTW (`Zone.Identifier`) + `ShellExecuteW`. Workspace biometric unlock **fails closed** (`bypassForTest` strictly `#[cfg(test)]` only; Vault master password fallback when Hello unavailable). Per-workspace `externalAgentPolicy` forces private spaces to `"blocked"`. Real HMAC-SHA256 `CheckpointAuthority` gates destructive/mutating agent actions. CredUI checks `EqualSid`; Named Pipe enforces user-only DACL + `PIPE_REJECT_REMOTE_CLIENTS`. |
| **Information Disclosure** | Trackers, CNAME cloaking (or DoH proxy leak), bounce trackers, fingerprinting, WebRTC/DNS leaks, `http://` credential autofill, Tor-exit login persistence, SSRF, prompt-injection exfiltration, private-mode leaks, or unencrypted secrets/sync payloads. | 2-engine `adblock-rust` (`content_engine` + `malware_engine`) + rule hashes, **CNAME uncloaking** (blocking + outgoing `Cookie` strip, skipped cleanly when proxy/Tor active via `should_skip_cname_doh_for_proxy()`, SSRF pinning, random DNS TX ID), **`BounceTracker`** origin storage purging, Anti-FP + `Sec-GPC: 1`, `--webrtc-ip-handling-policy=disable_non_proxied_udp`, WebView2 Tracking Prevention, SmartScreen default-on, `X-Aether-No-Lan: 1` when proxied, **`tor_ephemeral_private: true` default**, password/card autofill restricted to `https://` (except `http://localhost`, `127.0.0.1`, `::1`), SSRF/Teredo/short-octal-hex IPv4/cloud-metadata blocks, 4-layer `PromptInjectionFirewall`, password redaction in `SanitizedAxTree`, `zeroize`, DPAPI secrets, and client-side E2EE sync across all tiers. |
| **Denial of Service** | Cryptominers, popups, huge filter lists/CRX bombs, KDF DoS, redirect loops, or runaway tabs. | `malware_engine` blocks miners before fetch. Non-user-initiated popups blocked. Filter updater caps downloads at `15 MiB` (5-hop HTTPS redirect validation, ETag/304, off-thread recompile). Extension extractor caps at `64 MB` / `2,048` files. Vault/Sync bound `scrypt` (`log_n 12..=18`, `<= 256 MiB`). CNAME DoH worker uses bounded `sync_channel(256)` via `try_send` and `2,048`-entry TTL cache. `Condvar` ticker, EcoQoS, Job Object CPU cap, RAM limiter, `TrySuspend()`, and hibernation constrain resources. |
| **Elevation of Privilege** | Host memory corruption, XSS in Chrome UI/Reader Mode, or remote pipe abuse. | Memory-safe Rust host. Strict CSP on `aether-chrome://localhost`. Reader View extracts `{ tag, text }` in Rust (no `dangerouslySetInnerHTML`). `mcp_bridge.rs` rejects remote clients (`PIPE_REJECT_REMOTE_CLIENTS`) and caps request payloads at `1 MiB`. |

---

## 3. Shield Architecture (`crates/aether-shield`, `resource_filter.rs`, `navigation_gate/`)

```mermaid
flowchart LR
    NAV["NavigationStarting / NewWindowRequested"] --> PROTO{"Protocol Allowlist"}
    PROTO -- Blocked --> CANCEL["Cancel"]
    PROTO -- Allowed --> THREAT{"Safe Browsing & IDN Guard"}
    THREAT -- Threat --> WARN["Escaped Interstitial"]
    THREAT -- Clean --> BOUNCE["BounceTracker Hop\n(<2000ms, no gesture)"]
    BOUNCE --> REQ["add_WebResourceRequested"]
    REQ --> GPC["Sec-GPC: 1 + Whitelist Check"]
    GPC --> ENG["2 adblock::Engine (content_engine + malware_engine)\n+ tracker_rule_hashes + annoyance_rule_hashes"]
    ENG -- Match --> ACT["200 Surrogate (non-malware) or 204 No Content"]
    ENG -- Clean --> CNAME{"CnameCache Hit?\n(miss -> async aether-cname-doh)"}
    CNAME -- Blocked --> CBLK["204 + ShieldBlockedRequest (cname-uncloak)"]
    CNAME -- Cloaked Cookie --> STRIP["Tag Host + Strip Outgoing Cookie\n(WebView2 Set-Cookie is read-only)"]
    CNAME -- Clean --> ALLOW["Allow"]
```

- **2 `adblock::Engine` Instances + Rule Hashes:** `content_engine` and `malware_engine`, paired with `tracker_rule_hashes` and `annoyance_rule_hashes` for independent category toggles without duplicating engine memory.
- **Live Filter Updater (`updater/`):** Downloads community lists over SSRF-safe HTTPS (`15 MiB` cap, 5-hop redirect checks, ETag/304), including **AdGuard Turkish**, EasyList, EasyPrivacy, uBlock lists, URLHaus Malware, and Peter Lowe's list. Remote/custom lists are stripped of `TRUSTED_SCRIPTLET_PERMISSION`.
- **CNAME Uncloaking (`cname.rs`, `resource_filter.rs`):** Bounded TTL `CnameCache` (max `2,048` entries, `300 s` TTL / `60 s` error backoff) + `CloakedCookieHostSet` + non-blocking `"aether-cname-doh"` DoH worker (`ureq`, `3 s`/`4 s` timeouts, `redirects(0)`, SSRF DNS pinning, random DNS TX ID, Cloudflare/Google `application/dns-json`, RFC 8484 wire format for Quad9/Mullvad/AdGuard/NextDNS/custom). Skips clearnet DoH automatically whenever any proxy or Tor tunnel is active (`should_skip_cname_doh_for_proxy()`) so DNS never bypasses the active tunnel. **WebView2 Limitation:** COM response headers are read-only, so `Set-Cookie` cannot be mutated post-response; instead, cloaked hosts are tagged and outgoing `Cookie` headers are stripped.
- **Bounce-Tracking Defense (`bounce.rs`, `navigation_gate/`):** Tracks redirect hops per tab with `IsUserInitiated()` gesture flags, queues non-protected intermediate origins on `< 2000 ms` automated chains, and purges origin storage on `UserEvent::TabNavigated` / explicit IPC (`clear_origin_storage_cdp` or pending origin burns).

---

## 4. Vault v4 & Windows Hello v2 (`crates/aether-vault`, `vault_hello.rs`)

- **Crypto & Integrity:** Minimum 10-character master password; `scrypt` (`log_n = 17` prod / `12` test, `32`-byte salt, `<= 256 MiB`); per-entry AES-256-GCM with fresh `12`-byte `OsRng` nonce and domain-separated AAD; whole-vault HMAC-SHA256; monotonic idle auto-lock; `zeroize` on lock and `Drop`.
- **Protected Record Types (`VAULT_VERSION_V4`):**
  - Passwords & closed Shadow-DOM inline autofill (zero `window.__aether*` globals) + HIBP k-anonymity breach checks. **HTTP Autofill Restriction (`is_autofill_origin_allowed`):** Password and payment card autofill strictly require `https://`, except loopback dev origins (`http://localhost`, `http://127.0.0.1`, `http://[::1]`).
  - RFC 6238 TOTP
  - Payment Cards (`card:` AAD) & Addresses (`address:` AAD)
  - **Passkeys (`ES256` / `EdDSA`):** create, list, delete
  - **SSH Keys (`Ed25519` / `P-256`):** generate, unencrypted OpenSSH/raw import (with pubkey match check and temp buffer zeroization; encrypted PEM rejected), sign, list, delete
  - **Workspace API / Env Secrets:** save, list, reveal (30 s UI auto-clear), export `.env`, delete
- **`device-seamless` Mode Tradeoffs:** Optional `device-seamless` mode seals the Vault unlock key with Windows **DPAPI** (no master password prompt on launch) and sets `auto_lock_minutes = 0` (idle auto-lock bypassed; manual `vault:lock` remains available). This trades user-presence passphrase protection for convenience against anyone able to execute code under the same OS user session.
- **Lockout & Disk Hardening (`vault.lockout.json` Limit):** `vault.lockout.json` MAC binds to a DPAPI-sealed local pepper + vault header tag to block tampering/replay. **Known Local Limit:** A local attacker with write/delete permissions in the user's profile directory can delete `vault.lockout.json` to reset the persisted failure counter. Protected NTFS user-only DACLs (`harden_path_user_only_acl`) guard the profile directory and sensitive files.
- **Windows Hello v2:** `vault.hello.json` seals the vault-salt-bound unlock payload via **TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP) with entropy-bound DPAPI fallback (`protection: "tpm-cng" | "dpapi-fallback"`) and CredUI `EqualSid` caller verification.

---

## 5. Multi-Tier Zero-Knowledge E2EE Sync Security

- **Client-Side Envelope:** `scrypt` (`log_n = 17` prod / `12` test) + RFC 5869 `HKDF-SHA256` + `AES-256-GCM` + `HMAC-SHA256` (`SyncEnvelope` v1 / `AED2` delta blobs). Server/relay never sees plaintext.
- **Tier 1 — Sync v2 Relay (`aether-sync-server` & `workers/sync-relay`):**
  - **Fail-Closed Relay Secret:** `workers/sync-relay` removed all default pepper fallbacks and calls `requireHmacPepper(env)`, failing closed with HTTP `500` when `SYNC_HMAC_PEPPER` is missing.
  - **Required Pairing Code & Atomic Lockout:** Pairing always requires an out-of-band pairing code (never passed in `?code=` URL query strings to prevent access-log leaks): `GET /v2/pair/:room_id/msg` accepts the `X-Pairing-Code` header only, while `POST /v2/pair/:room_id/msg` accepts either the `X-Pairing-Code` header or `pairingCode` in the JSON body, protected by an atomic lockout counter against brute-force room probing.
  - **Honest Pairing Protocol & Versioned R2-CAS:** Pairing uses zero-knowledge **E2EE pairing code-room key transfer** (`scrypt` + `AES-256-GCM` with `room_id` domain-separated salt/AAD) rather than mathematical SPAKE2. Checkpoints enforce **versioned R2-CAS** using `ETag` / `If-Match` conditional writes to prevent lost updates.
  - **Transport & Auth:** `SyncRelayV2Client` enforces HTTPS-only + SSRF IP/DNS pinning + `redirects(0)` (explicit `allow_loopback_http` opt-in strictly for `127.0.0.1`/`::1`/`localhost`), HKDF-derived Bearer capability auth, `ETag`/`If-Match` CAS checkpoints, and encrypted Send-Tab envelopes.
- **Tier 2 — BYOC (`ByocFsTransport` & `ByocWebDavTransport`):** WebDAV password and Bearer token are DPAPI-sealed on disk (`encryptedWebdavPassword` / `encryptedWebdavToken`, owner-only DACL); IPC exposes only boolean presence flags (`hasWebdavPassword` / `hasWebdavToken`).
- **Tier 3 — BYOS HTTPS:** `is_ssrf_blocked_ip`, pre-dial DNS pinning, `redirects(0)`, `ETag`/`If-Match`, and `X-Aether-No-Lan: 1` when proxied.

---

## 6. `aether-tunnel`, Extensions, Updater, AI Firewall & MCP Bridge

- **`aether-tunnel` & `WorkspaceLaneRouter`:** Lazy 0-thread `Off` startup; DoH (`DohConnPool`); Fast-DPI TLS SNI splitting; embedded Arti Tor (`arti-client 0.49`, default `tor` feature, bridges, exit country, circuit rotation, **`tor_ephemeral_private: true` default** forcing ephemeral private tabs so logins/cookies do not persist across Tor exits, `.onion` v3 strictly gated to `TunnelMode::Tor`); custom upstream proxy; `WorkspaceLaneRouter` enforcing per-workspace route modes and workspace-prefixed Tor first-party isolation; clearnet DNS leak prevention (`X-Aether-No-Lan: 1`); SSRF/Teredo/short-octal-hex IPv4/cloud-metadata blocks.
- **Extensions (`webview2_hooks/extensions/crx.rs`, `ipc_extensions.rs`):** Pure-Rust zip-slip-safe extractor (`64 MB` / `2,048` files) + **CRX2/CRX3 cryptographic signature verification** (`RSA-SHA256` PKCS#1 v1.5, `ECDSA P-256` SHA-256, `Ed25519` `verify_strict`, plus `SignedData.crx_id` match and `manifest.key` ID check). Plain `.zip` installs work for local unpacked/dev archives without signatures. WebView2 API limits apply (no CWS 1-click install/updates, no `chrome.action` popups, no `chrome.sidePanel`, no MV2 opt-in policy).
- **Downloads & Updater:** Download URL allowlist (`https://`, `http://`, `blob:`, `data:`), filename sanitization, streaming SHA-256, NTFS MOTW (`Zone.Identifier`), and `ShellExecuteW`. Self-updater uses `FILE_SHARE_READ` single-handle TOCTOU protection, `SHA256SUMS.txt`, and `ed25519-dalek::verify_strict` (**default-off** unless built with `--features aether-app/require-release-signing`). Commercial Authenticode signing (`WINDOWS_SIGN_PFX`) is **default-off** and requires external credentials (`authenticodeSigned: false` reported honestly in `security:get-audit` for unsigned builds).
- **4-Layer `PromptInjectionFirewall` & Layer-2 Vision/RAG Privacy (`aether-pilot` + `ipc_media_ai/` + `rag_manager.rs`):**
  1. Rotating CSPRNG nonce `<untrusted_web_data nonce="...">` + tag-breakout neutralization (including visual untrusted-data guards).
  2. Local-only LLM enforcement for private, forgetful, and `strict_isolation` workspaces across text, multi-tab context, **and multimodal vision screenshots/attachments** (zero disk writes for CDP viewport capture; base64 never persisted to `localStorage`).
  3. Session taint tracking across cross-origin reads (case-insensitive `http://`/`https://` scheme handling).
  4. Hidden Unicode Tag (`U+E0000..=U+E0FFF`), bidi, zero-width, and markdown/HTML beacon stripping (also applied to `WorkCanvas` output and `HybridRagIndex` records).
  - **Private RAG Exclusion:** `HybridRagIndex` (`rag.rs`, `rag_manager.rs`) hard-rejects `is_private`, `ws-private`, `is_forgetful`, and `strict_isolation` entries during indexing and JSON import, caps at 5,000 docs (LRU), and writes `pilot_rag_index.json` atomically with hardened ACLs.
- **`UnifiedActionPolicy`, HMAC Checkpoints & `BoundedScheduler` (`policy.rs`, `checkpoints.rs`, `scheduler.rs`, `task_scheduler.rs`):**
  - A single `UnifiedActionPolicy` governs internal Pilot ReAct runs, declarative Skills (`skills.rs`, never able to downgrade `Tier3HardStop`), bounded scheduled tasks (`maxSteps` `1..=12`, `maxDurationSecs` `10..=300`, `allowedOrigins[]`), and external MCP clients.
  - Headless scheduled task Tier 2/3 actions never auto-approve: they transition deterministically to `PausedForCheckpoint` and emit `event:pilot-task-event` awaiting HITL approval.
  - `CheckpointAuthority` signs single-use, short-TTL `HMAC-SHA256` grants (`Zeroizing` key, constant-time check) bound to live `dom_node_hash` (`build_verify_handle_script` TOCTOU guard).
- **Opt-in Local Whisper (`voice_local.rs`):**
  - Default-off with `localOnly: true` invariant; zero cloud **audio** upload (raw audio capped at 10 MiB in explicitly zeroized memory buffers; temp WAV files deleted immediately even on error). Currently `.wav` file transcription only (**no live microphone capture yet**).
  - Model weights (`ggml-{tiny,base,small}{.en,}.bin` strict allowlist, path-traversal rejected) download only on explicit user action from the pinned HuggingFace `whisper.cpp` URL (512 MiB cap, atomic write + hardened ACL) and are verified against **`PINNED_MODEL_SHA256`**.
- **`Pure` Mode Zero-Alloc Dormancy:**
  - `PilotSlot::Dormant` guarantees 0 heap allocations, 0 background threads, 0 pipes/sockets, 0 RAG RAM, and 0 microphone handles. Downgrading to `Pure` cancels work expeditions, calls `scheduler.stop_all()`, `rag.clear()`, `shutdown_voice_on_pure()`, resets `taint_tracker`, disables `AI_CONTEXT_MENU_ENABLED`, and removes `mcp-bridge.json`.
- **Local Named Pipe MCP Bridge (`mcp_bridge.rs`):**
  - Windows Named Pipe `\\.\pipe\aether-mcp-<16hex>` with user-only DACL and `PIPE_REJECT_REMOTE_CLIENTS` (Unix socket fallback).
  - True 256-bit `OsRng` bearer token (`aether_vault::generate_hex_token_256()`) stored in owner-only hardened `<data_dir>/mcp-bridge.json`, verified in constant time (`-32001` on bad/missing token), removed on downgrade to `Pure` or shutdown.
  - Enforces `PilotSlot` dormancy (`Pure` = 0 threads / 0 pipes), per-workspace `ExternalAgentPolicy`, real HMAC-SHA256 `CheckpointAuthority`, password field redaction/hard-block, and `dom_node_hash` TOCTOU verification on `click`/`type`.
- **Workspace & PWA Hardening:** Fail-closed biometric workspace unlock (`bypassForTest` strictly `#[cfg(test)]` only; Vault master password fallback when OS Hello is unavailable). PWA launcher (`pwa_launcher.rs`) validates public URLs, sanitizes Windows reserved/traversal filenames, checks CLI tokens, and enforces boundary checks on shortcut removal.

---

## 7. Runtime Audit & Fuzzing

- **`security:get-audit`** reports live runtime booleans: `cspEnforced`, `sandboxEnabled`, `contextIsolation`, `nodeIntegrationDisabled`, `httpsOnly`, `antiFingerprint`, `shieldEnabled`, `smartscreenEnabled`, `strictTrackingPrevention`, `strictOriginIsolation`, `ed25519KeyConfigured`, `authenticodeSigned`, and `helloHardwareBacked`.
- **4 `cargo-fuzz` / libFuzzer Targets (`fuzz/fuzz_targets/`):** `fuzz_net_ssrf`, `fuzz_omnibox`, `fuzz_shield_threat`, and `fuzz_vault_envelope`.
- **Verified Automated Suite (v4.6.0 Wave 1–2):** `cargo clippy -p aether-app -p aether-core --all-targets -- -D warnings` clean (`0` warnings), `aether-core` lib `122/122` passed, `npm run tokens:check` & `npm run typecheck` (incl. `workers/sync-relay/tsconfig.json`) clean, and `498` passed Vitest tests (`2` build-audit tests opt-in via `npm run test:build` / `AETHER_BUILD_AUDIT=1`) across `65` files.
