# Aether Browser — Security Architecture & Threat Model

**Version:** 3.0.0 (Dual-Mode Native D2D Shell + Aura WebView2 · Waves 5–8 Verified)  
**Scope:** Rust Memory Safety, `SharedTabEnvManager` WebView2 Isolation, STRIDE Threat Model, Closed Shadow-DOM Autofill & Authenticated WebMessage Bridge, Built-In-Only Shield Scriptlets & Single-Pass `evaluate_network_request_fast`, `aether-tunnel` (`.onion` v3 + Bridges + Ephemeral Private Tor), SmartScreen Default-On & Tracking Prevention, Zip-Slip-Safe MV3/Chrome Extension Extractor, Download & Ed25519 Self-Updater Security, Vault v2 (Passwords + Cards/Addresses + TPM-CNG Hello + NTFS DACLs), BYOS E2EE Sync, and Continuous Adversarial Fuzzing

---

## 1. Security Philosophy & Trust Boundaries

Aether Browser enforces a **Zero-Trust Web Content** architecture backed by **Rust's compile-time memory safety** and **Windows OS-level WebView2 AppContainer sandboxing**. Eliminating Electron completely removes the Node.js/V8 host attack surface.

Four concentric trust boundaries protect the user:
1. **Boundary A (Untrusted Web → OS WebView2 AppContainer & `SharedTabEnvManager` Isolation):** Every web tab runs inside an OS-sandboxed Microsoft Edge WebView2 renderer process managed by `SharedTabEnvManager` (`ICoreWebView2Environment10::CreateCoreWebView2ControllerOptions` → `SetProfileName` per workspace + `SetIsInPrivateModeEnabled`), using a single shared Direct HTTP/3 QUIC environment (`--enable-quic`) or a lazy Tunneled environment. Untrusted web tabs **never** receive the `wry` JSON-RPC `ipc_handler`. The only host channel on web tabs is the narrowly scoped `WebMessage` bridge (`crates/aether-app/src/webview2_hooks/ipc_bridge.rs`), gated by a per-tab **256-bit CSPRNG closure-scoped `__aetherToken`** (zero page-visible `window.__aether*` JS globals; immune to `Object.prototype.toJSON` hijacking), paired with a **closed Shadow-DOM inline autofill pill** (zero `window.__aether*` globals) and restricted to four typed channels:
   - `__aetherSelection`: selection mini-toolbar actions (`copy`, `search`, `open`, `translate`) with trimmed text `<= 8192` bytes (`MAX_SELECTION_TEXT_LEN`).
   - `__aetherPassword`: vault autofill/save prompts (`form-detected`, `field-focused`, `submitted`), restricted to `http://`/`https://` origins with bounded `title` (`<= 256` chars), `username` (`<= 256` chars), and `password` (`<= 512` chars).
   - `__aetherMediaState`: Picture-in-Picture state updates (`{ isPip: boolean }`).
   - `__aetherScrollY`: scroll position updates (`u64` clamped to `u32`).
2. **Boundary B (Chrome UI `aether-chrome://localhost` in Mode A `persist:chrome` or Mode B Native D2D Shell → Rust Host):** In Mode A (`aura-webview`), the React Chrome UI is compiled into `aether-browser.exe` via `rust-embed` (`crates/aether-app/src/assets.rs`) and served exclusively from `aether-chrome://localhost` inside its own isolated WebView2 UserDataFolder (`Profiles/persist:chrome/`, rejecting all other hosts and `..`/`\` path traversal) with a strict Content Security Policy (`connect-src 'none'; object-src 'none'; script-src 'self'`). In Mode B (`--native-shell` / `shellEngine: "native-d2d"`), chrome renders natively in Rust (`aether-shell-native`) with zero Chrome/NTP WebView2 processes.
3. **Boundary C (WebView2 Network & Navigation Edge → `aether-shield` & `aether-tunnel`):** Every navigation (`NavigationStarting`), popup (`NewWindowRequested`), permission prompt (`PermissionRequested`), certificate error (`ServerCertificateErrorDetected`), and resource request (`add_WebResourceRequested`) passes through `crates/aether-app/src/webview2_hooks/` and `aether-shield` (`ShieldEngine::evaluate_network_request_fast`) before network bytes or unsafe schemes are processed, with outbound traffic optionally isolated through `crates/aether-tunnel` (`.onion` strictly gated to `TunnelMode::Tor`).
4. **Boundary D (Rust Host → Disk, TPM/DPAPI, NTFS DACLs, Extensions & Clipboard):** `StorageManager::try_new` acquires an exclusive OS `profile.lock` and enforces protected **NTFS user-only DACLs** (`harden_path_user_only_acl`) on the profile directory and sensitive files (`vault.enc.json`, `vault.hello.json`, lockout/pepper files, single-instance named pipe). Password, Card & Address Vault v2 secrets use **AES-256-GCM + AAD** (with `card:`/`address:` domain separation), **`scrypt` (`log_n = 17`)**, whole-vault **HMAC-SHA256**, DPAPI-pepper-bound lockout protection, and **`zeroize`**, while Windows Hello v2 uses **TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP) with DPAPI fallback and CredUI `EqualSid` verification. MV3/Chrome extension archives are unpacked by a **pure-Rust zip-slip-safe extractor** capped at **64 MB** and **2,048 files** (`CRX2`/`CRX3`/`ZIP`).

---

## 2. STRIDE Threat Model

| Category | Threat Scenario | Attack Surface | Concrete Mitigation in Aether (Wave 8 Verified) |
| :--- | :--- | :--- | :--- |
| **Spoofing** | Malicious webpage attempts to invoke Rust host IPC, forge WebMessages, detect/hook `window.__aether*`, spoof autofill UI, spoof brands via IDN homographs, or hijack local proxy. | Child `WebView2`, `WebMessage`, DOM JS, Omnibox, Local Proxy | Child tabs have **no `wry` JSON-RPC `ipc_handler`**. Scriptlets, WebMessage bridge, and **closed Shadow-DOM inline autofill pill** leave **zero page-visible `window.__aether*` globals** (using `WeakSet`/`WeakMap`/non-registered `Symbol()`), protected by a per-tab 256-bit CSPRNG closure-scoped token. **RFC 3492 punycode + mixed-script/brand homograph + userinfo guard** blocks spoofed domains. Chrome UI renders strictly from `aether-chrome://localhost` (`persist:chrome`). `aether-tunnel` enforces `subtle::ConstantTimeEq` Basic `Proxy-Authorization` (`407`), **`BasicAuthenticationRequested` gated on BOTH `uri_matches_local_proxy` (`127.0.0.1:<port>`) AND `auth_realm`**, and per-peer 407 failure rate limiting. |
| **Tampering** | On-path MITM downgrades HTTP traffic, serves a forged update binary/manifest, swaps staged updater files (TOCTOU), tampers with `vault.enc.json` or `vault.lockout.json`, performs zip-slip via extension packages, or injects remote filter scriptlets. | Network, Self-Updater, Downloads, Disk, Extensions, Filter Lists | **HTTPS-Only** upgrades `http://` → `https://` in `NavigationStarting`; **fail-closed DoH** (`DohConnPool` / `upstream.rs`) encrypts DNS; `TEMP_CERT_BYPASSES` scope per `(workspace/private, origin)`. **Updater (`updater.rs`)** enforces `FILE_SHARE_READ` single-handle TOCTOU verification, `SHA256SUMS.txt` checks, **`ed25519-dalek::verify_strict`** detached signature verification (optional compile-time `require-release-signing` / `AETHER_REQUIRE_RELEASE_SIGNING=1`), and conditional Authenticode check (`should_require_authenticode`). **Vault v2** binds per-entry AAD (including `card:` / `address:` domain separation) + whole-vault HMAC-SHA256; **`vault.lockout.json` MAC** binds to a **DPAPI-sealed local pepper + vault header tag**. **Pure-Rust MV3/Chrome extension extractor** enforces zip-slip path containment (`64 MB` / `2,048` file caps, `CRX2`/`CRX3`/`ZIP`). **Remote/custom filter lists are stripped of `TRUSTED_SCRIPTLET_PERMISSION`** (built-in bundled lists only). **NTFS user-only DACLs** protect the profile dir & sensitive files. |
| **Repudiation / Unauthorized Execution** | Malicious link or download launches `file://`, `javascript:`, `vbscript:`, `ms-msdt:`, `search-ms:`, or `data:text/html`; site silently grabs camera/mic; another OS user accesses CredUI/pipe; `.onion` invoked outside Tor; shell command injection via filename. | Navigation, Downloads, Permissions, Windows Hello, Named Pipe, Tor | **Fail-closed protocol allowlist** (`is_url_allowed`) in `NavigationStarting` & `NewWindowRequested`; **`.onion` navigation strictly gated to `TunnelMode::Tor`** (`is_onion_supported() == true`); **download URL allowlist** (`https://`, `http://`, `blob:`, `data:` only in `is_allowed_download_url`). **Persistent Per-Origin Permissions** (`permissions.json`) gate hardware/external links. Downloads sanitize filenames, write **NTFS MOTW (`Zone.Identifier`)**, verify SHA-256, and launch via **`ShellExecuteW`**. Windows Hello CredUI verifies caller **`EqualSid`** against the current process user; single-instance named pipe enforces a current-user-only DACL. |
| **Information Disclosure** | Trackers, 3P iframes, fingerprinting, WebRTC or OS clearnet DNS leaks when proxied, SSRF to loopback/cloud metadata, Private-mode Tor state or AI/translation leaks to disk, or Vault/Card/Address/Sync/AI keys exposed. | Web APIs, Network, Tunnel, Private Mode, Sync, RAM/Clipboard | **4-engine `adblock-rust`** (`evaluate_network_request_fast`) blocks ads/trackers/3P iframes. **Default-on all-frame Anti-FP** (with safe `WEBGL_debug_renderer_info` normalization) + **`Sec-GPC: 1`** + `--webrtc-ip-handling-policy=disable_non_proxied_udp` + real **`STRICT`/`BALANCED`/`NONE` WebView2 Tracking Prevention** + **SmartScreen default-on (opt-out)** on web tabs. When ANY proxy is active, OS clearnet DNS is skipped (**`X-Aether-No-Lan: 1`**). **`aether-tunnel`** blocks short/octal/hex IPv4, Teredo (`2001:0000::/32`), self-loops & cloud metadata; Arti/Tor isolates circuits via **`X-Aether-First-Party`** and supports **Ephemeral Private Tor (`tor_ephemeral_private`)**. **Private-mode guards** block external AI/cloud translation context & disk leaks. **`zeroize`** wipes Vault/Hello/Sync keys; `aiApiKey` & Sync state use **DPAPI**; native Win32 clipboard scrubbing clears copied secrets. |
| **Denial of Service** | Cryptominer WASM, popup storms, filter-list or extension archive OOM bombs, KDF DoS, redirect loops, or runaway tabs exhausting CPU/RAM. | Network, Popups, Updater, Extensions, Vault/Sync, Background Tabs | **`adblock-rust`** cancels cryptominer/malware requests before download. **`NewWindowRequested`** blocks non-user-initiated popups. Filter updater enforces SSRF-safe resolver, **5-hop manual HTTPS redirect validation**, **15 MiB cap**, ETag/304, and off-thread recompilation. Extension extractor enforces **64 MB / 2,048 file** bounds. Vault/Sync enforce strict `scrypt` bounds (`log_n 12..=18`, `r 1..=8`, `p 1..=4`, `<= 256 MiB`). **Condvar ticker**, **EcoQoS**, **Job Object CPU Cap**, **PID-filtered RAM Limiter**, **`TrySuspend()`**, and **Hibernation** cap resource usage. |
| **Elevation of Privilege** | Memory corruption in browser host, XSS in Chrome UI or Reader Mode attempting code execution. | Host Process, Chrome UI, Reader View | Host written in **memory-safe Rust** (zero Electron/Node.js). Chrome UI (`persist:chrome`) enforces strict CSP on `aether-chrome://localhost` (`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none';`) + `X-Content-Type-Options: nosniff`. **Reader Mode** extracts plain `{ tag, text }` blocks in Rust with **zero `dangerouslySetInnerHTML`**. |

---

## 3. Native Rust & WebView2 Security Hardening Matrix

| Control | Chrome UI WebView (`persist:chrome` · `aether-chrome://localhost`) | Child Web Tab (`WebView2`) |
| :--- | :---: | :---: |
| **Static Embedded Origin (`rust-embed`)** | Yes (`aether-chrome://localhost` only, path-traversal blocked) | No (external web origins) |
| **Strict CSP (`object-src 'none'`, `connect-src 'none'`)** | Yes (`crates/aether-app/src/assets.rs`) | Site-governed |
| **`wry` JSON-RPC `ipc_handler` Bound** | Yes (typed `IPC_INVOKE.*` channels) | **Never** |
| **Web-Tab `WebMessage` Bridge (`ipc_bridge.rs`) & Autofill UI** | N/A | **CSPRNG 256-bit closure token + closed Shadow-DOM inline autofill pill + zero `window.__aether*` globals + 4 typed channels** |
| **Edge Native Autofill & Password Autosave** | Disabled | **Disabled (`SetIsGeneralAutofillEnabled(false)`, `SetIsPasswordAutosaveEnabled(false)`)** |
| **WebView2 Tracking Prevention** | N/A | **Real `STRICT` / `BALANCED` / `NONE` profile (`strictTrackingPrevention` & `blockThirdPartyCookies`)** |
| **Microsoft Defender SmartScreen** | Stripped on offline Chrome UI (`persist:chrome`) | **Default-On (Opt-Out)** via `shield.smartscreenEnabled` (`true` by default) |
| **`AdditionalBrowserArguments` Hardening** | Minimal isolated args (Edge WebOOUI/Privacy Sandbox/SmartScreen stripped) | **Single Direct HTTP/3 QUIC env (`--enable-quic`) + lazy Tunneled env (`--proxy-server`), `--webrtc-ip-handling-policy=disable_non_proxied_udp`, Privacy Sandbox disabled, `PartitionedCookies`, `EncryptedClientHello`, native `CalculateNativeWinOcclusion`, opt-in `StrictOriginIsolation` (`false` default)** |
| **`add_WebResourceRequested` Shield Hook** | N/A | **Yes (`COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL`, single-pass `evaluate_network_request_fast` + surrogates + `Sec-GPC: 1`)** |
| **`NavigationStarting` & `NewWindowRequested` Gates** | N/A | **Protocol allowlist + `.onion` gated to `TunnelMode::Tor` + Safe Browsing/IDN + param strip + HTTPS-Only + popup block** |
| **`PermissionRequested` Handler** | N/A | **Persistent per-origin allow/deny/ask (`permissions.json`)** |
| **`AddScriptToExecuteOnDocumentCreated`** | None | **All-frame Cosmetic CSS + Built-in-Only Scriptlets + Anti-FP (zero `window.__aether*`)** |
| **OS AppContainer Sandbox & `SharedTabEnvManager`** | Enabled (`Profiles/persist:chrome/` in Mode A) | **Enabled + `CreateCoreWebView2ControllerOptions` (`SetProfileName` per workspace + `SetIsInPrivateModeEnabled`)** |
| **MV3 / Chrome Extensions** | None | **Pure-Rust zip-slip-safe extractor (`64 MB` / `2,048` file caps, `CRX2`/`CRX3`/`ZIP`) + WebView2 COM extension lifecycle** |
| **Node.js / Electron Exposure** | **Zero (Purged)** | **Zero** |

### Runtime Security Audit (`security:get-audit` in `ipc_security.rs`)
Settings (`PrivacySecuritySection.tsx`) inspects real runtime state reported by `security:get-audit`:
- `cspEnforced`, `sandboxEnabled`, `contextIsolation`, `nodeIntegrationDisabled`
- `httpsOnly`, `antiFingerprint`, `shieldEnabled`
- `smartscreenEnabled`, `strictTrackingPrevention`, `strictOriginIsolation`
- `ed25519KeyConfigured` (whether a non-zero release Ed25519 public key is compiled/configured)
- `authenticodeSigned` (live `WinVerifyTrust` check on the running `aether-browser.exe`)
- `helloHardwareBacked` (whether `vault.hello.json` uses TPM-CNG hardware protection)

---

## 4. 4-Engine Network & Built-In-Only Scriptlet Shield (`crates/aether-shield`)

```mermaid
flowchart LR
    NAV["NavigationStarting / NewWindowRequested"] --> PROTO{"Protocol Allowlist<br/>(Fail-Closed)"}
    PROTO -- Blocked --> CANCEL["Cancel Navigation"]
    PROTO -- Allowed --> THREAT{"Safe Browsing &<br/>RFC 3492 IDN Guard"}
    THREAT -- Threat --> WARN["Escaped HTML<br/>Warning Interstitial"]
    THREAT -- Clean --> CLEAN["Single-Pass Tracking Param Strip<br/>& HTTPS-Only Upgrade"]
    CLEAN --> REQ["add_WebResourceRequested<br/>(All Resource Contexts + Accurate Main-Frame Check)"]
    REQ --> GPC["Inject Sec-GPC: 1<br/>(when Privacy Active)"]
    GPC --> WL{"Whitelisted or<br/>Site Override Off?"}
    WL -- Yes --> ALLOW["Allow Request"]
    WL -- No --> ENGINES["4-Engine adblock-rust (RwLock) via evaluate_network_request_fast<br/>ad | tracker | malware | annoyance<br/>(3P iframe document -> subdocument)"]
    ENGINES -- Matched + Surrogate --> SURR["200 OK Surrogate (COM IStream + Exact MIME + CORS)<br/>(Bypassed for Malware -> 204)"]
    ENGINES -- Matched --> BLK["204 No Content (Zero Bytes Fetched)<br/>No X-Aether-Shield Oracle Header"]
    ENGINES -- Clean --> ALLOW
```

### Key Shield Capabilities
1. **4-Engine Category Isolation, Single-Pass Fast Path & Off-Thread Recompilation (`crates/aether-shield/src/lib.rs`):** Separate `ad_engine`, `tracker_engine`, `malware_engine`, and `annoyance_engine` enforce toggles independently without cross-category leakage via single-pass **`ShieldEngine::evaluate_network_request_fast`**, with warm snapshot metadata verification and off-thread filter recompilation.
2. **Untrusted Filter List Privilege Stripping:** Unsigned remote and custom filter lists (`updater.rs`, `snapshot.rs`) are explicitly **stripped of `TRUSTED_SCRIPTLET_PERMISSION`**; trusted scriptlets (`scriptlets.rs`) execute exclusively from bundled built-in lists compiled with `TRUSTED_SCRIPTLET_PERMISSION`.
3. **Zero Page-Visible `window.__aether*` Globals & Safe WebGL Normalization (`scriptlets.rs`):** All-frame injection uses `WeakSet`/`WeakMap` and non-registered `Symbol()` references so pages cannot detect or tamper with Aether hooks via `window.__aether*` probes. Anti-Fingerprinting applies deterministic Canvas/AudioContext jitter alongside restored safe `WEBGL_debug_renderer_info` normalization and `Sec-GPC: 1`.
4. **Scoped Certificate Bypasses & Honest TLS Reporting (`security_cert.rs`):** `SiteSecurityInfo` never fabricates TLS metadata; temporary TLS error overrides (`TEMP_CERT_BYPASSES`) are strictly scoped per `(workspace/private, origin)` and cleared when private sessions end or browsing data is cleared.
5. **SSRF-Safe Remote Filter Updates (`updater.rs`):** Enforces an SSRF-safe resolver, 5-hop manual HTTPS redirect validation, 15 MiB streaming cap, ETag/304 caching, and **`X-Aether-No-Lan: 1`** when routed through `aether-tunnel`.

---

## 5. Vault v2 (Passwords, Cards & Addresses), TPM-CNG Windows Hello, NTFS DACLs & BYOS E2EE Sync

### 5.1 Pure-Rust Vault v2 & Closed Shadow-DOM Autofill (`crates/aether-vault`)
- **Master Password Policy & Auto v1 → v2 Migration:** Minimum **10 characters** (`MIN_MASTER_PASSWORD_LEN = 10`). Legacy v1 vaults automatically migrate to v2 on unlock.
- **Key Derivation, Domain-Separated AAD & Integrity:** `scrypt` (`log_n = 17` / `N = 131,072`, `r = 8`, `p = 1` in production; `log_n = 12` under `#[cfg(test)]`, `MAX_SCRYPT_MEM_BYTES = 256 MiB`, `salt >= 16` bytes), per-entry AES-256-GCM + AAD—covering passwords as well as **encrypted Payment Cards & Addresses (`VaultCard` / `VaultAddress`) with `card:` / `address:` AAD domain separation**—whole-vault **HMAC-SHA256** (`integrityMac`), monotonic idle auto-lock, and `zeroize` on lock/`Drop`.
- **Closed Shadow-DOM Inline Autofill Pill:** Web-page inline autofill renders inside a **closed Shadow-DOM pill** with **zero `window.__aether*` page-visible globals**, preventing host page scripts from probing or tampering with autofill suggestions.
- **DPAPI-Pepper-Bound Lockout MAC:** `vault.lockout.json` brute-force attempt counters and exponential lockout timestamps are authenticated by an HMAC bound to a **DPAPI-sealed local pepper + vault header tag** (preventing salt-only lockout tampering).
- **Protected NTFS User-Only DACLs (`secrets.rs` / `storage/mod.rs`):** `harden_path_user_only_acl` applies `DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION` granting `FILE_ALL_ACCESS` strictly to the current user SID and `LOCAL SYSTEM` on the profile directory and sensitive Vault/Hello/lockout files.
- **TOTP, Generator, Health & HIBP:** Pure-Rust RFC 6238 TOTP, `OsRng` rejection-sampled Password Generator, Health analyzer, and k-anonymity HIBP breach checks (`vault:check-breaches`).

### 5.2 Windows Hello v2 (`crates/aether-app/src/vault_hello.rs`)
- **TPM-CNG Primary + DPAPI Fallback:** `vault.hello.json` (version 2) seals the vault-salt-bound unlock payload with hardware-backed Windows **TPM-CNG** (`MS_PLATFORM_CRYPTO_PROVIDER` RSA-2048 OAEP, `protection: "tpm-cng"`) when available, falling back cleanly to entropy-bound DPAPI (`protection: "dpapi-fallback"`).
- **OS Consent & CredUI `EqualSid` Verification:** Uses WinRT `UserConsentVerifier` with `CredUIPromptForWindowsCredentialsW` fallback; CredUI responses verify the unpacked user SID matches the active process token via **`EqualSid`**.
- **1-Click Unlock & Master Password Fallback:** Available directly inside **`PasswordPopover.tsx`** and **`VaultUnlockScreen.tsx`**, always preserving Master Password unlock and shared 5-attempt lockout enforcement.

### 5.3 Zero-Knowledge BYOS E2EE Sync (`crates/aether-core/src/sync.rs` & `ipc_sync.rs`)
- **Cryptography:** `scrypt` (`log_n = 17` prod / `12` test, `<= 256 MiB`) + RFC 5869 `HKDF-SHA256` subkey expansion (`enc_key`, `mac_key`, opaque `namespace_id`) + `SyncEnvelope` v1 (`AES-256-GCM` + canonical AAD + `HMAC-SHA256`, `<= 32 MiB`).
- **Synced Domains:** Deterministic LWW + Tombstone CRDT merge across **Bookmarks**, **Settings** (excluding local DPAPI secrets and OS paths), **Workspaces** (excluding `is_private == true`), **Reading List**, **History**, **Open Tabs**, and the **already-encrypted `vault.enc.json` ciphertext envelope** (local sync state sealed via DPAPI `AETHERSYNCSTATE1:`).
- **Transport:** Local `.aethersync` atomic bundle export/import and optional **Bring-Your-Own-Server (BYOS)** HTTPS client with `is_ssrf_blocked_ip`, pre-dial DNS pinning, `redirects(0)`, `ETag`/`If-Match` optimistic concurrency, and `X-Aether-No-Lan: 1` when proxied. A hosted centralized cloud sync server intentionally does not exist.

---

## 6. Download, Ed25519 Updater, Tunnel & Adversarial Fuzzing

### 6.1 Download Security (`limiter.rs` & `webview2_hooks/downloads.rs`)
- **URL Allowlist:** `is_allowed_download_url` permits strictly `https://`, `http://`, `blob:`, and `data:` (blocking `file://`, `javascript:`, `vbscript:`, `ms-msdt:`, `search-ms:`, `smb:`, etc.).
- **Filename, MOTW, SHA-256 & Safe Launch:** Sanitizes filenames, stamps NTFS **Mark-of-the-Web (`Zone.Identifier`, `ZoneId=3`)**, verifies streaming SHA-256 (`sha2`), flags dangerous extensions, and opens/reveals via Win32 **`ShellExecuteW`**.

### 6.2 Native Self-Updater (`updater.rs` & `.github/workflows/release.yml`)
- **TOCTOU Prevention & HTTPS Pinning:** Opens staged binaries with a single Windows handle (`FILE_SHARE_READ`) during PE `MZ` + SHA-256 verification and enforces HTTPS-only GitHub release URLs (`redirects(0)` + validated redirect hops).
- **`ed25519-dalek::verify_strict` Signature Verification:** Verifies detached `SHA256SUMS.txt.sig` signatures using `ed25519_dalek::VerifyingKey::verify_strict` (rejecting malleable and small-order signatures). Compile-time feature **`require-release-signing`** (or `AETHER_REQUIRE_RELEASE_SIGNING=1`) makes Ed25519 release signature verification mandatory.
- **Authenticode Status (Honest Exclusion):** Commercial Windows Authenticode code-signing certificate (`WINDOWS_SIGN_PFX`) is an external release-signing credential (Ed25519 manifest signing + PE check hook exist; unsigned builds report `authenticodeSigned: false` in `security:get-audit`).

### 6.3 `aether-tunnel` Isolation (`crates/aether-tunnel`)
- **Lazy 0-Thread Startup & SSRF / Proxy Auth Hardening:** `TunnelManager::start_lazy_off_with_preferred_port` spawns zero background threads when Tunnel is `Off`. Rejects short/octal/hex IPv4, Teredo (`2001:0000::/32`), loopback/self-loop targets, and cloud metadata endpoints. Enforces `subtle::ConstantTimeEq` Basic `Proxy-Authorization`, per-peer 407 failure rate limiting, and WebView2 `BasicAuthenticationRequested` gated on **BOTH `uri_matches_local_proxy` (`127.0.0.1:<port>`) AND `auth_realm`**.
- **No Clearnet DNS Leak When Proxied:** Outbound host HTTP clients (`translator.rs`, `updater.rs`, `sync.rs`) skip OS clearnet DNS resolution whenever any proxy is active and pass `X-Aether-No-Lan: 1` for tunnel-side SSRF enforcement.
- **Tor `.onion` v3, Pluggable Transport Bridges & Ephemeral Private Tor:** Embedded Arti/Tor (`arti-client` `onion-service-client` + `bridge-client`) supports **`.onion` v3 hidden services** (`is_onion_supported() == true`), with **`.onion` strictly gated to `TunnelMode::Tor`** so `.onion` requests fail closed outside Tor mode; supports **pluggable transport bridge lines (`tor_bridges`)**, **Ephemeral Private Tor (`tor_ephemeral_private`)**, and first-party circuit isolation (`X-Aether-First-Party`).

### 6.4 Private-Mode Guards & External Translation Notice
- Private tabs and forgetful-domain pages block external AI page-context extraction and cloud translation calls, keep screenshots strictly in-memory, and support `ai:cancel`.
- When a user invokes translation on a non-private page, the UI surfaces an explicit **external translation privacy notice** noting that page/selected text is sent to the configured translation endpoint.

### 6.5 Continuous Adversarial Fuzzing & Regression Suite (`fuzz/`)
- **4 `cargo-fuzz` / libFuzzer Targets:** `fuzz_net_ssrf`, `fuzz_omnibox`, `fuzz_shield_threat`, and `fuzz_vault_envelope` with curated seed corpora under `fuzz/corpus/`.
- **Workspace Property & Adversarial Suites:** `adversarial_regression.rs` + `wave5_models_telemetry.rs` (`aether-core`), `adversarial_threat.rs` + `fast_path.rs` (`aether-shield`), `integration_tests.rs` (`aether-tunnel`), `adversarial_envelope.rs` + `wave5_cards_addresses.rs` (`aether-vault`), and `d2d_shell_integration.rs` (`aether-shell-native`) pass as part of **578** Rust workspace tests (`cargo test --workspace --no-fail-fast`).
