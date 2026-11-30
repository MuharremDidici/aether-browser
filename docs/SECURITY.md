# Aether Browser v2 — Security Architecture & Threat Model

**Version:** 2.0 (Native Rust + System WebView2 + `adblock-rust`)  
**Scope:** Rust Memory Safety, WebView2 AppContainer Isolation, STRIDE Threat Model, Network/Cosmetic Ad-Blocking, Anti-Fingerprinting, and Pure-Rust AES-256-GCM Vault

---

## 1. Security Philosophy & Trust Boundaries

Aether Browser v2 enforces a **Zero-Trust Web Content** architecture backed by **Rust's compile-time memory safety** and **Windows OS-level WebView2 AppContainer sandboxing**. Migrating from Electron to Native Rust eliminates the entire Node.js/V8 host attack surface.

Four concentric trust boundaries protect the user:
1. **Boundary A (Untrusted Web → OS WebView2 AppContainer):** Every web tab runs inside an OS-sandboxed Microsoft Edge WebView2 renderer process with **zero** IPC bindings to the Rust host (`ipc_handler` is never attached to web tabs).
2. **Boundary B (Chrome UI `aether://` → Rust Host):** The React Chrome UI is embedded at compile time via `rust-embed` and served exclusively over the read-only `aether://` custom protocol. Its `wry` JSON-RPC `ipc_handler` accepts strictly typed channels (`IPC_INVOKE.*`) and rejects arbitrary filesystem/shell commands.
3. **Boundary C (WebView2 Network Edge → `aether-shield`):** Every subresource and navigation request passes through `ICoreWebView2::add_WebResourceRequested` and is evaluated by Brave's **`adblock-rust`** engine before any network fetch occurs.
4. **Boundary D (Rust Host → Disk Storage):** Password Vault secrets are encrypted at rest by **`crates/aether-vault`** using pure-Rust **AES-256-GCM** + **`scrypt`** + **`zeroize`**, ensuring derived keys are cryptographically wiped from RAM on lock or drop.

---

## 2. STRIDE Threat Model

| Category | Threat Scenario | Attack Surface | Concrete Mitigation in Aether v2 |
| :--- | :--- | :--- | :--- |
| **Spoofing** | Malicious webpage tries to invoke Rust host IPC or spoof the Omnibox / Vault modal. | Child `WebView2`, `wry` IPC | Child tab WebViews have **no `ipc_handler`** and cannot call `window.ipc.postMessage` into the Rust dispatcher. Chrome UI is served exclusively from compiled `rust-embed` assets on `aether://`. Strict `set_bounds()` layout prevents web views from overlapping the Chrome UI. |
| **Tampering** | On-path MITM downgrades HTTP traffic, or local attacker tampers with `vault.enc.json` or downloaded binaries. | Network, Downloads, Disk | **HTTPS-Only** upgrades `http://` to `https://`. **Downloads** compute streaming **SHA-256** (`sha2` crate). **Vault** uses AES-256-GCM authenticated encryption; any bit modification invalidates the 128-bit GCM auth tag. |
| **Repudiation** | Silent background permission grants or unauthorized protocol execution (`file://`, `ms-msdt:`, `javascript:`). | Navigation / Protocol Handler | Strict protocol allowlist (`https:`, `http:`, `aether:`, `about:blank`) enforced before navigation. Arbitrary OS URI schemes and untrusted `file://` navigations are blocked. |
| **Information Disclosure** | Cross-site trackers, Canvas/WebGL/Audio fingerprinting, URL tracking parameters, or Vault key lingering in RAM. | Web APIs, URLs, Memory | **`adblock-rust`** blocks EasyPrivacy trackers & strips `utm_*`/`fbclid`/`gclid`. **Anti-Fingerprinting** injected via `AddScriptToExecuteOnDocumentCreated`. **Private Workspaces** exclude history/sessions from disk. **`zeroize`** wipes derived vault keys from memory on `lock()` and `Drop`. |
| **Denial of Service** | Cryptominer WASM scripts, popup storms, or memory-leaking background tabs exhausting system RAM/CPU. | `add_WebResourceRequested`, Background Tabs | **`adblock-rust`** cancels cryptominer domains/scripts with empty `204` before download. **`ICoreWebView2_3::TrySuspend()`** freezes background tabs at 0% CPU. **Hibernation** destroys idle WebViews completely. |
| **Elevation of Privilege** | Memory corruption in browser host or XSS in Chrome UI attempting RCE. | Host Process, Chrome UI | Host written in **memory-safe Rust** (zero Node.js, zero `remote` module, zero `eval()`). Chrome UI enforces strict CSP (`default-src 'self' aether:; script-src 'self' aether:; object-src 'none'`). |

---

## 3. Native Rust & WebView2 Security Hardening

| Control | Chrome UI WebView (`aether://`) | Child Web Tab (`WebView2`) |
| :--- | :---: | :---: |
| **Static Embedded Origin (`rust-embed`)** | Yes (`aether://`) | No (external web origins) |
| **`wry` `ipc_handler` Bound** | Yes (JSON-RPC validated) | **Never** |
| **`add_WebResourceRequested` Shield Hook** | N/A | **Yes (`COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL`)** |
| **`AddScriptToExecuteOnDocumentCreated`** | None | **Cosmetic CSS + YouTube Cleaner + Anti-FP** |
| **OS AppContainer Sandbox** | Enabled | Enabled |
| **Node.js / Native FS Exposure** | **Zero (No Node.js)** | **Zero** |
| **DevTools in Production** | Disabled | User-togglable (`F12`) |

---

## 4. Network & Cosmetic Shield Architecture (`crates/aether-shield`)

Aether v2 integrates Brave's battle-tested **`adblock-rust`** (`adblock` crate) directly into the native Windows WebView2 network pipeline:

```mermaid
flowchart LR
    REQ["ICoreWebView2::add_WebResourceRequested<br/>(All Resource Contexts)"] --> WL{"Origin in<br/>Allowlist?"}
    WL -- Yes --> ALLOW["Allow Request"]
    WL -- No --> PARAMS["Strip Tracking Params<br/>(utm_*, fbclid, gclid)"]
    PARAMS --> ADBLOCK["adblock-rust Engine<br/>(EasyList + EasyPrivacy + uBlock<br/>+ Cryptominers + Custom Rules)"]
    ADBLOCK -- Matched --> BLK["CreateWebResourceResponse<br/>204 No Content (Zero Bytes Fetched)<br/>Emit Live Counter to Chrome UI"]
    ADBLOCK -- Clean --> HTTPS{"HTTPS-Only &<br/>http:// ?"}
    HTTPS -- Yes --> UPG["Upgrade to https://"]
    HTTPS -- No --> ALLOW
```

### Key Capabilities
1. **Pre-Download Network Interception (`add_WebResourceRequested`):**
   - Registers `AddWebResourceRequestedFilter("*", COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)`.
   - Evaluates `(request_url, source_url, resource_type)` in `aether_shield::ShieldEngine` in **< 0.1 ms**.
   - Blocked ads, trackers, telemetry beacons, and cryptominers immediately receive an empty **HTTP 204 No Content** response before any socket connection or JavaScript parse occurs.
2. **Cosmetic CSS Element Hiding & YouTube Ad Cleaner (`AddScriptToExecuteOnDocumentCreated`):**
   - Injects domain-matched cosmetic CSS rules from `adblock-rust` to collapse residual ad slots, promoted cards, and consent overlays.
   - Injects a lightweight **YouTube Ad Cleaner** script that removes ad banners/overlays and fast-forwards/skips ad containers cleanly without breaking video playback.
3. **Anti-Fingerprinting Injection (`AddScriptToExecuteOnDocumentCreated`):**
   - Deterministic per-session ±1 LSB noise on `HTMLCanvasElement.prototype.toDataURL` / `getImageData`.
   - Normalized `WEBGL_debug_renderer_info` vendor/renderer strings.
   - Subtle floating-point jitter on `AudioBuffer.prototype.getChannelData`.
   - Clamped `navigator.hardwareConcurrency` (`4`) and `navigator.deviceMemory` (`8`).
   - Sets `navigator.globalPrivacyControl = true` (`Sec-GPC: 1`).

---

## 5. Pure-Rust Encrypted Password Vault (`crates/aether-vault`)

Implemented with 100% pure-Rust, audited cryptographic crates (`aes-gcm`, `scrypt`, `rand`, `zeroize`):

- **Key Derivation (`scrypt`):** Derives a 256-bit master key from the user's master password using `scrypt::Params` (`log_n = 14` → `N = 16384`, `r = 8`, `p = 1`, `len = 32`) and a cryptographically random 32-byte salt (`OsRng`).
- **Authenticated Encryption (`aes-gcm`):** Encrypts the serialized vault entries with **AES-256-GCM** using a freshly generated 96-bit (12-byte) random nonce on **every** write.
- **Compile-Time Memory Zeroization (`zeroize`):** The in-memory derived key wrapper implements `Zeroize` + `ZeroizeOnDrop`. Calling `vault.lock()` or dropping the vault struct deterministically overwrites the key buffer with zeroes (resistant to compiler dead-store elimination).
- **Atomic Persistence:** Writes `vault.enc.json.tmp` and atomically renames to `%APPDATA%\AetherBrowser\vault.enc.json` — zero plaintext ever touches disk.
- **Unbiased Password Generator:** Uses `rand::rngs::OsRng` with rejection sampling for 16–64 character passphrases.

---

## 6. Download Security

- **Streaming SHA-256 (`sha2` crate):** Computes SHA-256 digests on completed downloads so users can verify binary integrity directly in the Downloads panel.
- **Dangerous Extension Warnings:** Flags Windows executable/script formats (`.exe`, `.msi`, `.bat`, `.cmd`, `.ps1`, `.vbs`, `.js`, `.scr`, `.hta`, `.lnk`, `.dll`) with `isDangerous: true` and never auto-executes downloads.
