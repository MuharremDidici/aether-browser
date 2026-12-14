# Aether Browser v2 — Security Architecture & Threat Model

**Version:** 2.6.7 (Native Rust + System WebView2 + 4-Engine `adblock-rust` + Aether Tunnel + Hardened Vault Pro)  
**Scope:** Rust Memory Safety, WebView2 AppContainer & Container Isolation, STRIDE Threat Model, Authenticated WebMessage Bridge, 4-Engine Network/Scriptlet Shield, `aether-tunnel` Proxy/DoH/Tor Isolation, Safe Browsing & IDN Guard, Download & Self-Updater Security, and Hardened Pure-Rust Vault Pro + DPAPI Secrets

---

## 1. Security Philosophy & Trust Boundaries

Aether Browser v2 enforces a **Zero-Trust Web Content** architecture backed by **Rust's compile-time memory safety** and **Windows OS-level WebView2 AppContainer sandboxing**. Eliminating Electron completely removes the Node.js/V8 host attack surface.

Four concentric trust boundaries protect the user:
1. **Boundary A (Untrusted Web → OS WebView2 AppContainer & Container Partition):** Every web tab runs inside an OS-sandboxed Microsoft Edge WebView2 renderer process isolated to its workspace's dedicated `WebContext` data directory (`Profiles/<partition>/`) or ephemeral temp directory for Private mode. Untrusted web tabs **never** receive the `wry` JSON-RPC `ipc_handler`. The only host channel on web tabs is the narrowly scoped `WebMessage` bridge (`crates/aether-app/src/webview2_hooks/ipc_bridge.rs`), gated by a per-tab **256-bit CSPRNG closure-scoped `__aetherToken`** (never exposed on `window`, hardened against `Object.prototype.toJSON` hijacking) and strictly restricted to four typed message channels:
   - `__aetherSelection`: selection mini-toolbar actions (`copy`, `search`, `open`, `translate`) with trimmed text `<= 8192` bytes (`MAX_SELECTION_TEXT_LEN`).
   - `__aetherPassword`: vault autofill/save prompts (`form-detected`, `field-focused`, `submitted`), restricted to `http://`/`https://` origins with bounded `title` (`<= 256` chars), `username` (`<= 256` chars), and `password` (`<= 512` chars).
   - `__aetherMediaState`: Picture-in-Picture state updates (`{ isPip: boolean }`).
   - `__aetherScrollY`: scroll position updates (`u64` clamped to `u32`).
2. **Boundary B (Chrome UI `aether://localhost` → Rust Host):** The React Chrome UI is compiled into `aether-browser.exe` via `rust-embed` (`crates/aether-app/src/assets.rs`) and served exclusively from `aether://localhost` (rejecting all other hosts and `..`/`\` path traversal) with a strict Content Security Policy. Its `wry` JSON-RPC `ipc_handler` accepts only typed `IPC_INVOKE.*` channels.
3. **Boundary C (WebView2 Network & Navigation Edge → `aether-shield` & `aether-tunnel`):** Every navigation (`NavigationStarting`), popup (`NewWindowRequested`), permission prompt (`PermissionRequested`), certificate error (`ServerCertificateErrorDetected`), and resource request (`add_WebResourceRequested`) passes through `crates/aether-app/src/webview2_hooks/` and `aether-shield` before network bytes or unsafe schemes are processed, with outbound traffic optionally isolated through the local `crates/aether-tunnel` proxy.
4. **Boundary D (Rust Host → Disk & Clipboard Storage):** Password Vault secrets are encrypted at rest by **`crates/aether-vault`** using pure-Rust **AES-256-GCM with AAD**, **`scrypt` (`log_n = 17`)**, whole-vault **HMAC-SHA256**, persistent lockout tracking (`vault.lockout.json`), and full **`zeroize`** memory wiping. AI API keys (`aiApiKey`) are encrypted in `settings.json` via Windows **DPAPI** (`crates/aether-core/src/secrets.rs`), and copied secrets use native Win32 clipboard scrubbing (`clipboard:*`).

---

## 2. STRIDE Threat Model

| Category | Threat Scenario | Attack Surface | Concrete Mitigation in Aether v2.6.7 |
| :--- | :--- | :--- | :--- |
| **Spoofing** | Malicious webpage attempts to invoke Rust host IPC, forge WebMessages, spoof a trusted brand via IDN homographs, or hijack local proxy. | Child `WebView2`, `WebMessage`, Omnibox, Local Proxy | Child tabs have **no `wry` JSON-RPC `ipc_handler`**. All 4 web-tab `WebMessage` channels (`__aetherSelection`, `__aetherPassword`, `__aetherMediaState`, `__aetherScrollY`) require a per-tab 256-bit CSPRNG closure-scoped `__aetherToken` (immune to `Object.prototype.toJSON` leaks) and strict payload validation. **RFC 3492 punycode + mixed-script/brand homograph + userinfo guard** blocks spoofed domains in `NavigationStarting` & `NewWindowRequested`. Chrome UI renders exclusively from `aether://localhost` (`rust-embed`). `aether-tunnel` enforces constant-time Basic `Proxy-Authorization` (`407 Proxy Authentication Required`). |
| **Tampering** | On-path MITM downgrades HTTP traffic, swaps staged updater binary (TOCTOU), tampers with `vault.enc.json`, or alters downloads. | Network, Self-Updater, Downloads, Disk | **HTTPS-Only** upgrades `http://` → `https://` in a single `NavigationStarting` pass (respecting allowlist & per-site overrides), **fail-closed DoH** (`upstream.rs`, `doh.rs`) encrypts DNS queries, and `TEMP_CERT_BYPASSES` are scoped per workspace/private origin (`security_cert.rs`). **Native Self-Updater (`updater.rs`, `release.yml`)** eliminates TOCTOU via single-handle `FILE_SHARE_READ` verification, fail-closed `SHA256SUMS.txt` digest checks (`strictUpdateSignature`), and Authenticode signing + `signtool verify /pa /v` + `SignedUninstaller` in release builds. **Vault Pro** protects every entry with AES-256-GCM + AAD (binding entry ID & version) **and** a whole-vault HMAC-SHA256 MAC. **Downloads** verify streaming **SHA-256** (`sha2`) and write NTFS **Mark-of-the-Web** (`Zone.Identifier`). |
| **Repudiation / Unauthorized Execution** | Malicious link launches `file://`, `javascript:`, `vbscript:`, `ms-msdt:`, `search-ms:`, or `data:text/html`; site silently grabs camera/mic; shell command injection via filename; untrusted filter scriptlet execution. | Navigation, Permissions, Downloads, Shield Scriptlets | **Fail-closed protocol allowlist** (`is_url_allowed`) enforced in both `NavigationStarting` and `NewWindowRequested` (`.unwrap_or(false)` on lock failure). **Persistent Per-Origin Permissions** (`permissions.json`) gate camera, mic, geolocation, notifications, clipboard, media, and external links via WebView2 `PermissionRequested`. Downloads sanitize filenames (`limiter::sanitize_filename`), block SSRF targets, and open/reveal safely via Win32 **`ShellExecuteW`** (never shell-interpolated `cmd.exe`). Built-in scriptlets require `TRUSTED_SCRIPTLET_PERMISSION` gating (`scriptlets.rs`). |
| **Information Disclosure** | Cross-site trackers, third-party ad iframes, fingerprinting, WebRTC leaks, SSRF to loopback/cloud metadata, Private-mode leaks to external AI/cloud translation/disk, or Vault/AI keys in RAM/disk/clipboard. | Web APIs, Network, Tunnel, Private Mode, Memory/Clipboard | **4-engine `adblock-rust`** blocks ads, trackers, and 3P iframes (`subdocument`). **Default-on all-frame Anti-Fingerprinting** (with `location.ancestorOrigins` fallback) + **`Sec-GPC: 1`** + `--webrtc-ip-handling-policy=disable_non_proxied_udp` + Privacy Sandbox & `msSmartScreenProtection` telemetry disabled + WebView2 Tracking Prevention. **`aether-tunnel`** rejects short/octal/hex IPv4, Teredo (`2001:0000::/32`), & self-loops, blocks cloud metadata across all modes, and uses HTTPS exit-IP probes. **Private-mode guards** block external AI context & cloud translation and keep screenshots in-memory only (`translator.rs`, `ipc_media_ai.rs`). **`zeroize`** wipes Vault keys/secrets on `lock()`/`Drop`; `aiApiKey` uses **DPAPI** (`secrets.rs`); native Win32 clipboard scrubbing clears copied secrets (`clipboard:*`). |
| **Denial of Service** | Cryptominer WASM scripts, popup storms, filter-list OOM bombs, redirect loops, or runaway tabs exhausting CPU/RAM. | Network, Popups, Updater, Background Tabs | **`adblock-rust`** cancels cryptominer/malware requests before download. **`NewWindowRequested`** blocks non-user-initiated popups (`IsUserInitiated()`). Filter list updater (`aether-shield/src/updater.rs`) enforces an SSRF-safe resolver, **5-hop manual HTTPS redirect validation**, a **15 MiB streaming cap**, ETag/304 caching, and atomic writes. **Win32 Job Object CPU Limiter**, **RAM Limiter**, delayed **`TrySuspend()`**, and **Hibernation** cap resource usage. |
| **Elevation of Privilege** | Memory corruption in browser host, XSS in Chrome UI or Reader Mode attempting code execution. | Host Process, Chrome UI, Reader View | Host written in **memory-safe Rust** (zero Electron/Node.js). Chrome UI enforces strict CSP on `aether://localhost` (`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none';`) plus `X-Content-Type-Options: nosniff`. **Reader Mode** extracts plain `{ tag, text }` blocks in Rust and renders sanitized React elements with **zero `dangerouslySetInnerHTML`**. |

---

## 3. Native Rust & WebView2 Security Hardening Matrix

| Control | Chrome UI WebView (`aether://localhost`) | Child Web Tab (`WebView2`) |
| :--- | :---: | :---: |
| **Static Embedded Origin (`rust-embed`)** | Yes (`aether://localhost` only, path-traversal blocked) | No (external web origins) |
| **Strict CSP (`object-src 'none'`, `connect-src 'none'`)** | Yes (`crates/aether-app/src/assets.rs`) | Site-governed |
| **`wry` JSON-RPC `ipc_handler` Bound** | Yes (typed `IPC_INVOKE.*` channels) | **Never** |
| **Web-Tab `WebMessage` Bridge (`ipc_bridge.rs`)** | N/A | **CSPRNG 256-bit closure token + 4 typed channels (`__aetherSelection`, `__aetherPassword`, `__aetherMediaState`, `__aetherScrollY`)** |
| **Edge Native Autofill & Password Autosave** | Disabled | **Disabled (`SetIsGeneralAutofillEnabled(false)`, `SetIsPasswordAutosaveEnabled(false)`)** |
| **WebView2 Tracking Prevention** | N/A | **Aligned with `blockThirdPartyCookies` / `antiFingerprint` (`STRICT`/`BALANCED`)** |
| **`AdditionalBrowserArguments` Hardening** | Shared WebView2 env | **DoH flags (or `--proxy-server` + `--disable-quic` when Tunnel active), `--webrtc-ip-handling-policy=disable_non_proxied_udp`, Privacy Sandbox & `msSmartScreenProtection` disabled, `PartitionedCookies`, `StrictOriginIsolation`, `EncryptedClientHello`** |
| **`add_WebResourceRequested` Shield Hook** | N/A | **Yes (`COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL`, 4-engine + surrogates + `Sec-GPC: 1`)** |
| **`NavigationStarting` & `NewWindowRequested` Gates** | N/A | **Protocol allowlist + Safe Browsing/IDN + param strip + HTTPS-Only + popup block** |
| **`PermissionRequested` Handler** | N/A | **Persistent per-origin allow/deny/ask (`permissions.json`)** |
| **`AddScriptToExecuteOnDocumentCreated`** | None | **All-frame Cosmetic CSS + 37+ Scriptlets + YouTube Cleaner + Anti-FP** |
| **OS AppContainer Sandbox & Container Partition** | Enabled | **Enabled + Dedicated Workspace `WebContext` (`Profiles/<partition>/`) / Ephemeral Private Dir** |
| **Node.js / Electron Exposure** | **Zero (Purged)** | **Zero** |

### Privacy vs. Security Trade-Off: `msSmartScreenProtection` Disabled
In `crates/aether-app/src/webview2_hooks/theme_eco.rs`, WebView2 is launched with `msSmartScreenProtection` included in `--disable-features=...`.
- **Rationale (Privacy):** Microsoft Defender SmartScreen in Edge/WebView2 transmits visited URLs, file metadata, and telemetry probes to external Microsoft cloud endpoints. Disabling `msSmartScreenProtection` ensures Aether emits **zero** background URL telemetry to third-party cloud reputation services during normal browsing.
- **Compensating Controls & Trade-Off:** Because cloud SmartScreen URL lookups inside the renderer are turned off, Aether relies on **local, offline-first protections**: the 4-engine `aether-shield` malware & Safe Browsing filter lists, RFC 3492 IDN homograph detection, the fail-closed protocol allowlist, and NTFS **Mark-of-the-Web (`Zone.Identifier`, `ZoneId=3`)** written to downloaded files so Windows Defender/SmartScreen still inspects downloaded executables at launch time.

---

## 4. 4-Engine Network & Scriptlet Shield (`crates/aether-shield`)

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
    WL -- No --> ENGINES["4-Engine adblock-rust (RwLock)<br/>ad | tracker | malware | annoyance<br/>(3P iframe document -> subdocument)"]
    ENGINES -- Matched + Surrogate --> SURR["200 OK Surrogate (COM IStream + Exact MIME + CORS)<br/>(Bypassed for Malware -> 204)"]
    ENGINES -- Matched --> BLK["204 No Content (Zero Bytes Fetched)<br/>No X-Aether-Shield Oracle Header"]
    ENGINES -- Clean --> ALLOW
```

### Key Shield Capabilities
1. **4-Engine Category Isolation (`crates/aether-shield/src/lib.rs`):** Separate `ad_engine`, `tracker_engine`, `malware_engine`, and `annoyance_engine` ensure toggles (`blockAds`, `blockTrackers`, `blockCryptominers`, `blockMalware`, `blockAnnoyances`, `blockCookieBanners`) and per-site overrides (`SiteShieldOverride`) enforce independently without cross-category leakage.
2. **Third-Party Iframe Blocking & `$redirect` Surrogates:** Tracks per-tab top-level URLs (stripping `#fragment`) so third-party ad/tracker iframe `document` requests normalize to `subdocument` and are blocked. Built-in uBO/Brave surrogates (`noopjs`, `noopcss`, `nooptext`, `noophtml`, `noopjson`, `1x1.gif`, `1x1.png`, `adsbygoogle`, `ima3.js`, `google-analytics`, `gpt.js`) prevent site breakage while malware blocks strictly bypass surrogates for `204 No Content`. No `X-Aether-Shield` response header oracle is emitted.
3. **37+ All-Frame Scriptlets, Cosmetic CSS & Default-On Anti-Fingerprinting (`scriptlets.rs`):** Injected across all frames (no `window !== window.top` bailout) via `AddScriptToExecuteOnDocumentCreated`:
   - 37+ uBO/Brave scriptlets gated by `TRUSTED_SCRIPTLET_PERMISSION` (YouTube ad/overlay cleaner, anti-adblock defusers, `set-constant`, `abort-on-property-read`, etc.).
   - Domain cosmetic CSS and cookie banner auto-dismissal.
   - Deterministic session-scoped Anti-Fingerprinting (default-on) with `location.ancestorOrigins` fallback for third-party frame origin derivation: `HTMLCanvasElement.prototype.toDataURL` / `toBlob` / `CanvasRenderingContext2D.prototype.getImageData`, normalized `WEBGL_debug_renderer_info`, `AudioBuffer.prototype.getChannelData` jitter, clamped `navigator.hardwareConcurrency` / `deviceMemory`, and `navigator.globalPrivacyControl = true` paired with the `Sec-GPC: 1` HTTP request header.
4. **Scoped Certificate Bypasses & Honest TLS Reporting (`security_cert.rs`):** Aether never fabricates TLS certificate authorities or issuers; `SiteSecurityInfo` reports `certificate: None` when WebView2 does not expose parsed X.509 metadata and displays verified vs. unverified/unknown status honestly in `SiteInfoPopover`. Temporary TLS error overrides (`TEMP_CERT_BYPASSES`) are strictly scoped per workspace/private origin (`(scope, origin)`) and cleared automatically when private sessions end or browsing data is cleared.
5. **Bounded SSRF-Safe Remote Filter Updates (`crates/aether-shield/src/updater.rs`):** Optional community and custom filter list refreshes (EasyList, EasyPrivacy, uBlock, AdGuard Turkish, Peter Lowe) enforce an SSRF-safe DNS resolver, **5-hop manual HTTPS redirect validation**, a strict **15 MiB** download cap, **ETag / HTTP 304** caching, and atomic writes. No user identifiers or telemetry are transmitted.

---

## 5. Hardened Pure-Rust Password Vault Pro (`crates/aether-vault`) & DPAPI Secrets

Implemented in 100% pure Rust (`aes-gcm`, `scrypt`, `sha2`, `rand`, `zeroize`) with zero plaintext ever written to disk:

- **Master Password Policy & Auto v1 → v2 Migration:** Minimum **10 characters** enforced in both Rust (`MIN_MASTER_PASSWORD_LEN = 10`) and UI (`VaultPage.tsx`). Legacy v1 vaults automatically migrate to v2 (per-entry AAD + whole-vault HMAC-SHA256) on successful unlock.
- **Key Derivation (`scrypt`):** Derives a 256-bit master key using `scrypt` (`log_n = 17` / `N = 131,072`, `r = 8`, `p = 1` in production; `log_n = 12` under `#[cfg(test)]`) with a 32-byte `OsRng` salt and strict KDF deserialization bounds (`log_n 12..=18`, `r 1..=8`, `p 1..=4`, `MAX_SCRYPT_MEM_BYTES = 256 MiB` memory cap, `salt >= 16` bytes) to prevent KDF DoS/downgrade attacks.
- **Per-Entry AES-256-GCM + AAD, Whole-Vault HMAC-SHA256 & Corruption Distinction:**
  - Every entry is encrypted with a fresh 12-byte `OsRng` nonce and explicit Additional Authenticated Data (AAD) binding the entry ID and vault version (`version = 2`).
  - A whole-vault **HMAC-SHA256** integrity MAC covers the version, KDF header, verifier, and all sorted entries, detecting offline entry deletion, truncation, or swapping.
  - Vault loading distinguishes missing files from corrupted `vault.enc.json` files (marking corrupted vaults as initialized and refusing `setup`/`unlock` so data is never silently overwritten).
- **Persistent Brute-Force Resistance & Monotonic Idle Auto-Lock:**
  - **5 consecutive failed unlocks** trigger exponential backoff lockout (`30 s` base up to `1 hour`), persisted across restarts in **`vault.lockout.json`** and surfaced live in `VaultPage.tsx`.
  - Monotonic `Instant`-backed auto-lock is enforced across all vault accessors (`status`, `list`, `get`, `save`, `delete`, `totp`, `health`, etc.) honoring `autoLockMinutes` (default `15 min`).
- **Full Memory Zeroization (`zeroize`), DPAPI `aiApiKey` & Native Clipboard Scrubbing:**
  - Derived keys, MAC subkeys, temporary plaintext buffers, and every in-memory `VaultEntry` secret (`password`, `totp_secret`, `notes`) are explicitly zeroized on `lock()` and `Drop`.
  - AI provider credentials (`aiApiKey`) are encrypted at rest inside `settings.json` using Windows **DPAPI** (`CryptProtectData` / `CryptUnprotectData` in `crates/aether-core/src/secrets.rs`).
  - Native Win32 clipboard scrubbing (`clipboard:write-sensitive`, `clipboard:clear-if-matches`) clears copied secrets after timeout only if the clipboard contents still match the secret.
- **Vault Pro Capabilities:**
  - **PSL-Aware Origin Matching (`origins_match`):** Matches scheme + port + eTLD+1 (recognizing multi-tenant public suffixes like `github.io`, `vercel.app`, `pages.dev`, `co.uk`, `com.tr`).
  - **RFC 6238 TOTP 2FA Authenticator:** Pure-Rust HMAC-SHA1 Base32 TOTP generation with 30-second countdown.
  - **Unbiased CSPRNG Password Generator:** `OsRng` rejection sampling supporting configurable length (`8–64`) and uppercase/lowercase/digits/symbols options.
  - **Password Health & HIBP Breach Analyzer:** Computes a `0–100` vault security score flagging weak/common, short, reused, aged (`180+ days`), and 2FA-missing credentials, plus k-anonymity HIBP breach checks (`vault:check-breaches`, sending only the 5-hex SHA-1 prefix).

---

## 6. Download, Self-Updater, Tunnel & Private-Mode Security

### 6.1 Download Security (`crates/aether-app/src/limiter.rs` & `webview2_hooks/downloads.rs`)
- **SSRF & Filename Hardening:** Download URLs are validated against unsafe schemes/targets, and filenames are sanitized via `limiter::sanitize_filename` (stripping path separators, traversal, reserved Windows device names, and control characters).
- **NTFS Mark-of-the-Web (MOTW):** Completed downloads automatically receive an NTFS Alternate Data Stream (`<file>:Zone.Identifier` with `ZoneId=3`) via `limiter::write_motw` so Windows SmartScreen/Defender recognizes Internet origin.
- **Streaming SHA-256 (`sha2`):** Computes SHA-256 checksums for completed downloads, inspectable and copyable in `DownloadsPage.tsx`.
- **Safe File Launch & Explorer Reveal:** Open and Show-in-Folder actions use native Win32 **`ShellExecuteW`** (never `cmd.exe /c` shell interpolation) and never auto-execute downloads. Dangerous extensions (`.exe`, `.msi`, `.bat`, `.cmd`, `.ps1`, `.vbs`, `.js`, `.scr`, `.hta`, `.lnk`, `.dll`, etc.) are prominently flagged.

### 6.2 Native Self-Updater & Release Pipeline Security (`crates/aether-app/src/updater.rs` & `.github/workflows/release.yml`)
- **TOCTOU Prevention:** Binary verification opens the staged update with a single Windows file handle using **`FILE_SHARE_READ`** (blocking concurrent writes/renames during PE `MZ` header + SHA-256 verification and swap).
- **Fail-Closed Checksums & Strict Mode:** Enforces HTTPS-only GitHub release URLs (`redirects(0)` + validated redirect hops) and fail-closed **`SHA256SUMS.txt`** digest verification when `strictUpdateSignature` is enabled (or whenever `SHA256SUMS.txt` is advertised by the release).
- **Authenticode Signing & Digest Verification in CI/CD (`release.yml` & `installer/aether-setup.iss`):** When `WINDOWS_SIGN_PFX` is configured, release builds sign `aether-browser.exe`, the Inno Setup uninstaller (`SignedUninstaller=yes`), and the setup installer via `signtool.exe` (`SHA256` + DigiCert RFC 3161 timestamp), verify every executable with `signtool verify /pa /v`, and re-hash every binary against `SHA256SUMS.txt` before publishing.

### 6.3 `aether-tunnel` Isolation & SSRF Defense (`crates/aether-tunnel`)
- **Host & SSRF Hardening (`security.rs`):** Rejects short/octal/hex IPv4 forms, loopback/self-loop targets, and cloud metadata endpoints (`169.254.169.254`, `metadata.google.internal`, `metadata.azure.com`, etc.) across all proxy modes.
- **Local Proxy Authentication (`proxy.rs`):** Enforces constant-time Basic `Proxy-Authorization` validation returning `407 Proxy Authentication Required` to unauthorized local callers.
- **Fail-Closed DoH & HTTPS Exit-IP Probes (`upstream.rs`, `doh.rs`):** DNS-over-HTTPS fails closed when configured (no silent cleartext DNS fallback) and exit-IP diagnostics probe exclusively over HTTPS.

### 6.4 Private-Mode & Forgetful-Domain Guards (`translator.rs`, `ipc_media_ai.rs`)
- **No External Leakage in Private Mode:** Private tabs and forgetful-domain pages block external AI page-context extraction and cloud translation calls, and keep captured screenshots strictly in-memory without writing history or disk artifacts.
