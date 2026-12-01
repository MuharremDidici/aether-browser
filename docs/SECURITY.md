# Aether Browser v2 — Security Architecture & Threat Model

**Version:** 2.0 (Native Rust + System WebView2 + 4-Engine `adblock-rust` + Hardened Vault Pro)  
**Scope:** Rust Memory Safety, WebView2 AppContainer & Container Isolation, STRIDE Threat Model, Authenticated WebMessage Bridge, 4-Engine Network/Scriptlet Shield, Safe Browsing & IDN Guard, DoH & WebRTC Hardening, Download Security, and Hardened Pure-Rust Vault Pro

---

## 1. Security Philosophy & Trust Boundaries

Aether Browser v2 enforces a **Zero-Trust Web Content** architecture backed by **Rust's compile-time memory safety** and **Windows OS-level WebView2 AppContainer sandboxing**. Eliminating Electron completely removes the Node.js/V8 host attack surface.

Four concentric trust boundaries protect the user:
1. **Boundary A (Untrusted Web → OS WebView2 AppContainer & Container Partition):** Every web tab runs inside an OS-sandboxed Microsoft Edge WebView2 renderer process isolated to its workspace's dedicated `WebContext` data directory (or ephemeral temp directory for Private mode). Untrusted web tabs **never** receive the `wry` JSON-RPC `ipc_handler`. The only host channel on web tabs is the narrowly scoped selection-toolbar `WebMessage` bridge, which is gated by a per-tab **256-bit CSPRNG closure-scoped token** (never exposed on `window`, hardened against `Object.prototype.toJSON` hijacking) and strictly limited to `copy`/`search`/`open`/`translate` payloads (`<= 8192` bytes).
2. **Boundary B (Chrome UI `aether://localhost` → Rust Host):** The React Chrome UI is compiled into `aether-browser.exe` via `rust-embed` (`crates/aether-app/src/assets.rs`) and served exclusively from `aether://localhost` (rejecting all other hosts and `..`/`\` path traversal) with a strict Content Security Policy. Its `wry` JSON-RPC `ipc_handler` accepts only typed `IPC_INVOKE.*` channels.
3. **Boundary C (WebView2 Network & Navigation Edge → `aether-shield`):** Every navigation (`NavigationStarting`), popup (`NewWindowRequested`), permission prompt (`PermissionRequested`), and resource request (`add_WebResourceRequested`) passes through `webview2_hooks.rs` and `aether-shield` before network bytes or unsafe schemes are processed.
4. **Boundary D (Rust Host → Disk Storage):** Password Vault secrets are encrypted at rest by **`crates/aether-vault`** using pure-Rust **AES-256-GCM with AAD**, **`scrypt` (`log_n = 17`)**, whole-vault **HMAC-SHA256**, and full **`zeroize`** memory wiping.

---

## 2. STRIDE Threat Model

| Category | Threat Scenario | Attack Surface | Concrete Mitigation in Aether v2.0 |
| :--- | :--- | :--- | :--- |
| **Spoofing** | Malicious webpage attempts to invoke Rust host IPC, forge selection messages, or spoof a trusted brand via IDN homographs. | Child `WebView2`, `WebMessage`, Omnibox | Child tabs have **no `wry` JSON-RPC `ipc_handler`**. The selection-toolbar `WebMessage` requires a per-tab 256-bit CSPRNG closure-scoped token (immune to `Object.prototype.toJSON` leaks) and strict action/length validation. **RFC 3492 punycode + mixed-script/brand homograph + userinfo guard** blocks spoofed domains in `NavigationStarting` & `NewWindowRequested`. Chrome UI renders exclusively from `aether://localhost` (`rust-embed`). |
| **Tampering** | On-path MITM downgrades HTTP traffic, disk attacker tampers with `vault.enc.json` (deleting/swapping entries), or malicious download alters payload. | Network, Downloads, Disk | **HTTPS-Only** upgrades `http://` → `https://` in a single `NavigationStarting` pass (respecting allowlist & per-site overrides) and **DoH** encrypts DNS queries. **Vault Pro** protects every entry with AES-256-GCM + AAD (binding entry ID & version) **and** a whole-vault HMAC-SHA256 MAC detecting truncation, deletion, or swapping. **Downloads** verify streaming **SHA-256** (`sha2`) and write NTFS **Mark-of-the-Web** (`Zone.Identifier`). |
| **Repudiation / Unauthorized Execution** | Malicious link launches `file://`, `javascript:`, `vbscript:`, `ms-msdt:`, `search-ms:`, or `data:text/html`; site silently grabs camera/mic; shell command injection via downloaded filename. | Navigation, Permissions, Downloads | **Fail-closed protocol allowlist** (`is_url_allowed`) enforced in both `NavigationStarting` and `NewWindowRequested` (`.unwrap_or(false)` on lock failure). **Persistent Per-Origin Permissions** (`permissions.json`) gate camera, mic, geolocation, notifications, clipboard, media, and external links via WebView2 `PermissionRequested`. Downloads sanitize filenames (`limiter::sanitize_filename`), block SSRF targets, and open/reveal safely via Win32 **`ShellExecuteW`** (never shell-interpolated `cmd.exe`). |
| **Information Disclosure** | Cross-site trackers, third-party ad iframes, Canvas/WebGL/Audio fingerprinting, WebRTC local IP leaks, URL tracking parameters, Edge native autofill/password save, cross-workspace cookie leakage, or Vault keys lingering in RAM. | Web APIs, Network, Workspaces, Memory | **4-engine `adblock-rust`** blocks ads, trackers, and 3P iframes (`subdocument`). **Default-on all-frame Anti-Fingerprinting** + **`Sec-GPC: 1`** HTTP header + `--webrtc-ip-handling-policy=disable_non_proxied_udp` + Privacy Sandbox disabled + WebView2 Tracking Prevention (`STRICT`/`BALANCED`) + Edge autofill/autosave disabled. Single-pass `NavigationStarting` tracking param stripping (`utm_*`, `fbclid`, `gclid`). **Dedicated per-workspace `WebContext` data dirs** + ephemeral Private temp dirs (orphan-swept on startup). **`zeroize`** wipes derived keys, MAC subkeys, plaintext buffers, and all `VaultEntry` secrets on `lock()` / `Drop`. |
| **Denial of Service** | Cryptominer WASM scripts, popup storms, filter-list OOM bombs, or runaway tabs exhausting CPU/RAM. | Network, Popups, Updater, Background Tabs | **`adblock-rust`** cancels cryptominer/malware requests before download. **`NewWindowRequested`** blocks non-user-initiated popups (`IsUserInitiated()`). Filter list updater enforces a **15 MiB streaming cap**, ETag/304 caching, and atomic writes. **Win32 Job Object CPU Limiter**, **RAM Limiter**, delayed **`TrySuspend()`**, and **Hibernation** cap resource usage. |
| **Elevation of Privilege** | Memory corruption in browser host, XSS in Chrome UI or Reader Mode attempting code execution. | Host Process, Chrome UI, Reader View | Host written in **memory-safe Rust** (zero Electron/Node.js). Chrome UI enforces strict CSP on `aether://localhost` (`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self' data:; connect-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none';`) plus `X-Content-Type-Options: nosniff`. **Reader Mode** extracts plain `{ tag, text }` blocks in Rust and renders sanitized React elements with **zero `dangerouslySetInnerHTML`**. |

---

## 3. Native Rust & WebView2 Security Hardening Matrix

| Control | Chrome UI WebView (`aether://localhost`) | Child Web Tab (`WebView2`) |
| :--- | :---: | :---: |
| **Static Embedded Origin (`rust-embed`)** | Yes (`aether://localhost` only, path-traversal blocked) | No (external web origins) |
| **Strict CSP (`object-src 'none'`, `connect-src 'none'`)** | Yes (`crates/aether-app/src/assets.rs`) | Site-governed |
| **`wry` JSON-RPC `ipc_handler` Bound** | Yes (typed `IPC_INVOKE.*` channels) | **Never** |
| **Selection Toolbar `WebMessage` Bridge** | N/A | **CSPRNG 256-bit closure token + strict action/size allowlist** |
| **Edge Native Autofill & Password Autosave** | Disabled | **Disabled (`SetIsGeneralAutofillEnabled(false)`, `SetIsPasswordAutosaveEnabled(false)`)** |
| **WebView2 Tracking Prevention** | N/A | **Aligned with `blockThirdPartyCookies` / `antiFingerprint` (`STRICT`/`BALANCED`)** |
| **`AdditionalBrowserArguments` Hardening** | Shared WebView2 env | **DoH flags, `--webrtc-ip-handling-policy=disable_non_proxied_udp`, Privacy Sandbox disabled, `PartitionedCookies`** |
| **`add_WebResourceRequested` Shield Hook** | N/A | **Yes (`COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL`, 4-engine + surrogates + `Sec-GPC: 1`)** |
| **`NavigationStarting` & `NewWindowRequested` Gates** | N/A | **Protocol allowlist + Safe Browsing/IDN + param strip + HTTPS-Only + popup block** |
| **`PermissionRequested` Handler** | N/A | **Persistent per-origin allow/deny/ask (`permissions.json`)** |
| **`AddScriptToExecuteOnDocumentCreated`** | None | **All-frame Cosmetic CSS + 37+ Scriptlets + YouTube Cleaner + Anti-FP** |
| **OS AppContainer Sandbox & Container Partition** | Enabled | **Enabled + Dedicated Workspace `WebContext` / Ephemeral Private Dir** |
| **Node.js / Electron Exposure** | **Zero (Purged)** | **Zero** |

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
   - 37+ uBO/Brave scriptlets (YouTube ad/overlay cleaner, anti-adblock defusers, `set-constant`, `abort-on-property-read`, etc.).
   - Domain cosmetic CSS and cookie banner auto-dismissal.
   - Deterministic session-scoped Anti-Fingerprinting (default-on): `HTMLCanvasElement.prototype.toDataURL` / `toBlob` / `CanvasRenderingContext2D.prototype.getImageData`, normalized `WEBGL_debug_renderer_info`, `AudioBuffer.prototype.getChannelData` jitter, clamped `navigator.hardwareConcurrency` / `deviceMemory`, and `navigator.globalPrivacyControl = true` paired with the `Sec-GPC: 1` HTTP request header.
4. **Honest TLS Reporting:** Aether never fabricates TLS certificate authorities or issuers; `SiteSecurityInfo` reports `certificate: None` when WebView2 does not expose parsed X.509 metadata and displays verified vs. unverified/unknown status honestly in `SiteInfoPopover`.
5. **Bounded Remote Filter Updates (`updater.rs`):** Optional community filter list refreshes (EasyList, EasyPrivacy, uBlock, AdGuard Turkish, Peter Lowe) enforce a strict **15 MiB** download cap, **ETag / HTTP 304** caching, and atomic writes. No user identifiers or telemetry are transmitted.

---

## 5. Hardened Pure-Rust Password Vault Pro (`crates/aether-vault`)

Implemented in 100% pure Rust (`aes-gcm`, `scrypt`, `sha2`, `rand`, `zeroize`) with zero plaintext ever written to disk:

- **Master Password Policy:** Minimum **10 characters** enforced in both Rust (`MIN_MASTER_PASSWORD_LEN = 10`) and UI (`VaultPage.tsx`).
- **Key Derivation (`scrypt`):** Derives a 256-bit master key using `scrypt` (`log_n = 17` / `N = 131,072`, `r = 8`, `p = 1` in production; `log_n = 12` under `#[cfg(test)]`) with a 32-byte `OsRng` salt and strict KDF deserialization bounds (`log_n 12..=20`, `r 1..=16`, `p 1..=4`, `salt >= 16` bytes) to prevent KDF DoS/downgrade attacks.
- **Per-Entry AES-256-GCM + AAD & Whole-Vault HMAC-SHA256:**
  - Every entry is encrypted with a fresh 12-byte `OsRng` nonce and explicit Additional Authenticated Data (AAD) binding the entry ID and vault version (`version = 2`).
  - A whole-vault **HMAC-SHA256** integrity MAC covers the version, KDF header, verifier, and all sorted entries, detecting offline entry deletion, truncation, or swapping.
  - Setup refuses to overwrite an already-initialized vault file.
- **Brute-Force Resistance & Idle Auto-Lock:**
  - **5 consecutive failed unlocks** trigger exponential backoff lockout (`30 s` base up to `1 hour`), surfaced live in `VaultPage.tsx`.
  - `touch(now_ms)` / `check_auto_lock(now_ms)` enforces `autoLockMinutes` (default `15 min`).
- **Full Memory Zeroization (`zeroize`):** Derived keys, MAC subkeys, temporary plaintext buffers, and every in-memory `VaultEntry` secret (`password`, `totp_secret`, `notes`) are explicitly zeroized on `lock()` and `Drop`.
- **Vault Pro Capabilities:**
  - **PSL-Aware Origin Matching (`origins_match`):** Matches scheme + port + eTLD+1 (recognizing multi-tenant public suffixes like `github.io`, `vercel.app`, `pages.dev`, `co.uk`, `com.tr`).
  - **RFC 6238 TOTP 2FA Authenticator:** Pure-Rust HMAC-SHA1 Base32 TOTP generation with 30-second countdown.
  - **Unbiased CSPRNG Password Generator:** `OsRng` rejection sampling supporting configurable length (`8–64`) and uppercase/lowercase/digits/symbols options.
  - **Password Health Analyzer:** Computes a `0–100` vault security score and flags weak/common, short, reused, aged (`180+ days`), and 2FA-missing credentials.
  - **Safe Clipboard Auto-Clear:** `VaultPage.tsx` schedules a 30-second clipboard wipe and cleanly cancels timers on unmount/lock.

---

## 6. Download Security (`crates/aether-app/src/limiter.rs` & `webview2_hooks.rs`)

- **SSRF & Filename Hardening:** Download URLs are validated against unsafe schemes/targets, and filenames are sanitized via `limiter::sanitize_filename` (stripping path separators, traversal, reserved Windows device names, and control characters).
- **NTFS Mark-of-the-Web (MOTW):** Completed downloads automatically receive an NTFS Alternate Data Stream (`<file>:Zone.Identifier` with `ZoneId=3`) via `limiter::write_motw` so Windows SmartScreen/Defender recognizes Internet origin.
- **Streaming SHA-256 (`sha2`):** Computes SHA-256 checksums for completed downloads, inspectable and copyable in `DownloadsPage.tsx`.
- **Safe File Launch & Explorer Reveal:** Open and Show-in-Folder actions use native Win32 **`ShellExecuteW`** (never `cmd.exe /c` shell interpolation) and never auto-execute downloads. Dangerous extensions (`.exe`, `.msi`, `.bat`, `.cmd`, `.ps1`, `.vbs`, `.js`, `.scr`, `.hta`, `.lnk`, `.dll`, etc.) are prominently flagged.
