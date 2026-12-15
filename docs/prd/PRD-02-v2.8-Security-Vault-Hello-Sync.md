# PRD-02: Aether Browser v2.8 — Security, Vault Windows Hello, Zero-Knowledge E2EE Sync & Adversarial Fuzzing

**Document ID:** `PRD-02`  
**Target Milestone:** `v2.8.0` (Baseline: `v2.6.8` in [Cargo.toml](file:///Cargo.toml) & [src/shared/constants.ts](file:///src/shared/constants.ts))  
**Status:** Proposed Specification  
**Target Platform:** Windows 10 / 11 (x64) (`stable-x86_64-pc-windows-msvc`)  
**Owner Crates & Modules:** `crates/aether-vault`, `crates/aether-core`, `crates/aether-shield`, `crates/aether-tunnel`, `crates/aether-app`, `fuzz/`, `src/shared/`, `src/renderer/`

---

## 1. Executive Summary & Security Goals

### 1.1 Context (v2.6.8 Baseline)
Aether Browser `v2.6.8` establishes a Zero-Trust Web Content architecture built around a native Rust host (`aether-browser.exe`, ~27–29 MB) and OS-level Microsoft Edge WebView2 AppContainer sandboxing ([docs/SECURITY.md](file:///docs/SECURITY.md), [docs/ARCHITECTURE.md](file:///docs/ARCHITECTURE.md)):
- **Hardened Pure-Rust Password Vault Pro (`crates/aether-vault`):** AES-256-GCM with per-entry AAD (`aether-vault:v2:entry:{id}`), `scrypt` (`log_n = 17`, `r = 8`, `p = 1`, `MAX_SCRYPT_MEM_BYTES = 256 MiB`), whole-vault HMAC-SHA256 (`integrityMac`), persistent brute-force lockout (`vault.lockout.json`, 5-attempt threshold), RFC 6238 TOTP, HIBP k-anonymity breach checks, and `zeroize` wiping on `lock()` / `Drop`.
- **OS-Backed Secrets & SSRF Hardening (`crates/aether-core`):** Windows DPAPI (`dpapi:v1:` in [crates/aether-core/src/secrets.rs](file:///crates/aether-core/src/secrets.rs)), strict IP/CIDR/IPv6-tunnel SSRF checks (`is_ssrf_blocked_ip` in [crates/aether-core/src/net.rs](file:///crates/aether-core/src/net.rs)), and atomic JSON persistence (`StorageManager`).
- **4-Engine Shield & Tunnel (`crates/aether-shield`, `crates/aether-tunnel`):** IDN homograph/protocol gates ([crates/aether-shield/src/threat.rs](file:///crates/aether-shield/src/threat.rs)) and local authenticated HTTP/CONNECT proxy.

### 1.2 Milestone v2.8 Security Goals
Milestone `v2.8` closes the top three security and usability gaps without weakening any `v2.6.8` cryptographic or isolation invariant:

| Goal ID | Objective | Measurable Security & Engineering Target |
| :--- | :--- | :--- |
| **G-1** | **Hardware-Backed Convenience Unlock (FR-1)** | Unlock `PasswordVault` in `< 300 ms` after OS biometric/PIN user consent (`UserConsentVerifier` / `CredUIPromptForWindowsCredentialsW`) via DPAPI-sealed, vault-identity-bound unlock secret (`vault.hello.json`), with strict Master Password fallback and unified 5-attempt lockout enforcement (`vault.lockout.json`). |
| **G-2** | **Zero-Knowledge Cross-Device Sync (FR-2)** | Sync `Bookmarks`, `Settings` (excluding local DPAPI secrets), `Workspaces` (excluding `is_private == true` containers), and `ReadingList` via AES-256-GCM + `scrypt` + HKDF-SHA256 envelopes (`SyncEnvelope` v1) with deterministic LWW + Tombstone conflict resolution across local `.aethersync` bundles and SSRF-guarded BYOS HTTPS endpoints. Zero plaintext ever leaves the client. |
| **G-3** | **Continuous Adversarial Verification (FR-3)** | Four `cargo-fuzz` targets (`omnibox`, `net` SSRF, `aether-shield` threat/IDN, `aether-vault` + `sync` envelope) backed by deterministic corpus and property-based regression tests executed in `.github/workflows/ci.yml` via `cargo test --workspace` on stable Windows MSVC (`0` nightly requirement, `0` panics/OOMs). |
| **G-4** | **Contract & Locale Parity** | 100% pass on [tests/ipc-rust-parity.test.ts](file:///tests/ipc-rust-parity.test.ts) (bidirectional `IPC_INVOKE`, `IPC_EVENTS`, `nativeTransport.ts`, `previewFallback.ts`) and [tests/i18n-parity.test.ts](file:///tests/i18n-parity.test.ts) across all 5 locales (`tr`, `en`, `de`, `fr`, `es`). |

---

## 2. Explicit Out-of-Scope / Deferred Capabilities (Mandatory)

> [!IMPORTANT]
> **Windows Code Signing Certificate / Authenticode SmartScreen Signing is DEFERRED OUT OF SCOPE for Milestone v2.8.**  
> Per product owner decision, acquiring or integrating a commercial EV/OV Windows Code Signing Certificate, HSM/Azure Trusted Signing pipeline, or SmartScreen reputation workflow **MUST NOT** be implemented, scripted, or required as a release gate in `v2.8` code changes.

### 2.1 Explicit Scope Boundaries
1. **Deferred — Windows Code Signing / Authenticode SmartScreen:**
   - Existing conditional release-workflow hooks in `.github/workflows/release.yml` (`WINDOWS_SIGN_PFX`) and `installer/aether-setup.iss` (`SignedUninstaller=yes`) documented in [docs/SECURITY.md](file:///docs/SECURITY.md#L118) remain untouched as optional legacy scaffolding.
   - `v2.8` PRs and `.github/workflows/ci.yml` MUST NOT add certificate provisioning, `signtool.exe` CI gates, SmartScreen bypasses, or signing requirements.
2. **Out of Scope — Hosted Aether Cloud Sync Infrastructure:**
   - `v2.8` provides **local encrypted `.aethersync` file bundles** and an optional **Bring-Your-Own-Server (BYOS)** HTTPS endpoint client (`GET`/`PUT` opaque ciphertext blobs). Operating a multi-tenant Aether-hosted account/sync server, OAuth user accounts, or push notification relays is out of scope.
3. **Out of Scope — Cross-Device Sync of Password Vault Secrets & Private Sessions:**
   - `vault.enc.json` credentials, `vault.hello.json`, `aiApiKey` (DPAPI-sealed in `settings.json`), browsing `history.json`, `downloads.json`, and `is_private == true` workspace partitions MUST NOT be serialized into `SyncEnvelope` payloads in `v2.8`.
4. **Out of Scope — Native Rust Chrome UI Rewrite:**
   - Replacing the `aether://localhost` React Chrome UI with `crates/aether-shell-native` belongs to Milestone `v3.0` (`PRD-03`). `v2.8` extends the existing React 19 UI ([VaultUnlockScreen.tsx](file:///src/renderer/src/components/vault/VaultUnlockScreen.tsx), [VaultPage.tsx](file:///src/renderer/src/components/pages/VaultPage.tsx), [SettingsPage.tsx](file:///src/renderer/src/components/pages/SettingsPage.tsx)).

---

## 3. Functional & Security Requirements

### 3.1 FR-1: Windows Hello Biometric / PIN Vault Unlock

#### 3.1.1 Windows OS Consent & DPAPI Key-Wrapping Architecture
Windows Hello provides **local user presence/biometric/PIN verification**, while Windows DPAPI provides **OS-bound encryption at rest**. Because `CredUIPromptForWindowsCredentialsW` / `UserConsentVerifier` alone does not store arbitrary 256-bit cryptographic keys with vault-specific binding, `v2.8` pairs **OS user consent** with a **vault-identity-bound DPAPI envelope**:

1. **Primary OS Consent Prompt (`UserConsentVerifier` WinRT API) + Win32 Fallback (`CredUIPromptForWindowsCredentialsW`):**
   - Add WinRT/Win32 feature flags in [crates/aether-app/Cargo.toml](file:///crates/aether-app/Cargo.toml) (`windows` `0.60`: `Security_Credentials_UI`, `Win32_Security_Credentials`, `Foundation`, `Win32_System_WinRT`) or isolate OS calls in a dedicated module `crates/aether-app/src/vault_hello.rs`.
   - **Availability Check:** Query `UserConsentVerifier::CheckAvailabilityAsync()` on a background worker thread (MTA/STA safe). If `Available`, report `available: true`. If WinRT `UserConsentVerifier` is unavailable on an older Windows 10 SKU/session, probe `CredUIPromptForWindowsCredentialsW` capability; if no Windows Hello / OS credential prompt provider is configured, report `available: false` and `reason: "unavailable"`.
   - **Verification Prompt:** Invoke `UserConsentVerifier::RequestVerificationAsync(localized_message)` (or `CredUIPromptForWindowsCredentialsW` with `CREDUIWIN_ENUMERATE_CURRENT_USER` + `hwndParent = window_hwnd`) displaying the localized Aether Vault prompt (`locale_strings.rs`) anchored to the active browser HWND.
   - **Result Classification:**
     - `Verified` -> proceed to DPAPI unseal + vault unlock.
     - `Canceled` / `ERROR_CANCELLED` -> abort unlock cleanly, keep vault locked, **do not** increment `failed_attempts`, focus Master Password input.
     - `RetriesExhausted` / `DeviceBusy` / hardware auth failure -> keep vault locked, record failure per lockout rules (Section 3.1.3), fall back to Master Password.

2. **DPAPI-Sealed Unlock Secret Bound to Vault Identity (`vault.hello.json`):**
   - Stored alongside `vault.enc.json` (`%APPDATA%\AetherBrowser\vault.hello.json`), written atomically via `aether_core::storage::write_bytes_atomic`.
   - **What is sealed:** A `Zeroizing<[u8; 32]>` vault unlock key (the `scrypt`-derived `derived_key` for the active `vault.enc.json` `kdf.salt`, wrapped inside a binary payload containing `{ magic: b"AETHER-HELLO-V1", vault_salt_sha256: [u8; 32], derived_key: [u8; 32] }`).
   - **DPAPI Binding (`CryptProtectData`):** Extend [crates/aether-core/src/secrets.rs](file:///crates/aether-core/src/secrets.rs) with `encrypt_secret_bytes_with_entropy(plaintext: &[u8], entropy: &[u8])` and `decrypt_secret_bytes_with_entropy(stored: &str, entropy: &[u8])` using `CRYPTPROTECT_UI_FORBIDDEN` (`0x1`) and `p_optional_entropy` set to the deterministic **vault identity binding context**:
     - `entropy = SHA-256("aether-vault:hello-dpapi-v1:" || vault_kdf_salt_bytes || profile_dir_canonical_utf8)`
   - **Why `vault.enc.json` Integrity Still Holds:** Upon DPAPI unseal, `PasswordVault::unlock_with_derived_key` MUST still verify:
     1. `vault_salt_sha256 == SHA-256(persisted.kdf.salt)` (rejects cross-vault replay).
     2. `decrypt_bytes_with_aad(&persisted.verifier, &candidate_key, VERIFIER_AAD)` equals `VERIFIER_PLAINTEXT` in constant time (`constant_time_eq`).
     3. Whole-vault HMAC-SHA256 `persisted.integrity_mac == compute_vault_mac(persisted, &candidate_key)` in constant time.
     4. Decrypt all entries via `decrypt_persisted_entries(&persisted, &candidate_key, true)` (enforcing per-entry AAD and `persisted.version >= 2`; legacy v1 vaults MUST still be unlocked via Master Password first so v1 -> v2 migration runs before Hello can be enabled).

3. **Strict Master Password Fallback & Secret Clearing Lifecycle:**
   - **Strict Fallback:** `VaultUnlockScreen.tsx` ALWAYS keeps the Master Password input accessible (unless locked out by `lockoutSecs > 0`). Any Hello failure, cancellation, TPM/DPAPI error (`CryptUnprotectData` failure), or salt mismatch immediately surfaces a localized fallback message and clears/disables invalid Hello state if tampered/corrupt, without weakening the Master Password gate.
   - **Clearing Hello Secret on Lock / Master Password Change / Reset:**
     - **On every `lock()` / auto-lock / `Drop`:** All in-memory unsealed key material (`VaultSession::derived_key`, temporary `Zeroizing<[u8; 32]>` buffers, DPAPI `LocalBlobGuard` buffers) is **immediately zeroized in RAM** (`zeroize`). Re-unlocking ALWAYS requires a fresh interactive OS Hello consent prompt. Furthermore, when `VaultSettings.clearHelloOnLock` (strict security mode) or `security:panic-burn` is triggered, `vault.hello.json` on disk is also zeroized/overwritten and deleted immediately.
     - **On `change_master_password` (`vault:change-master-password`):** Because `kdf.salt` and `derived_key` rotate, `vault.hello.json` MUST be atomically deleted/invalidated on disk (and `helloEnabled` set to `false` in `VaultHelloStatus`) before resolving the IPC call. The user may optionally re-enroll Hello using the new master password.
     - **On `reset_vault` (`PasswordVault::reset_vault`):** `vault.hello.json` MUST be deleted from disk along with `vault.lockout.json`.
     - **On `vault:hello-disable`:** `vault.hello.json` MUST be securely unlinked from disk and any in-memory Hello cache wiped.

4. **Honoring 5-Fail Lockout Rules (`vault.lockout.json`):**
   - `PasswordVault` enforces `LOCKOUT_THRESHOLD = 5`, `BASE_LOCKOUT_MS = 30_000`, `MAX_LOCKOUT_MS = 3_600_000` with exponential backoff (`30s -> 60s -> 120s -> ... -> 3600s`) persisted with `compute_lockout_mac` in `vault.lockout.json` ([crates/aether-vault/src/lib.rs](file:///crates/aether-vault/src/lib.rs#L45-L47)).
   - `vault:unlock-hello` MUST acquire `vault_kdf_lock` and call `check_lockout(now_ms, true)` **before** invoking `UserConsentVerifier` / `CredUIPromptForWindowsCredentialsW`. If currently locked out, return the exact lockout error immediately without displaying any OS Hello prompt.
   - If OS Hello reports a verification failure (not user cancellation) OR DPAPI/verifier/MAC validation fails, `PasswordVault` MUST call `record_failed_attempt(now_ms)` and emit `event:vault-status` with updated `failedAttempts` and `lockedUntil`.
   - At `failed_attempts >= 5`, **both** `vault:unlock` and `vault:unlock-hello` are locked out simultaneously by the shared `vault.lockout.json` state.
   - Successful `vault:unlock-hello` resets `failed_attempts = 0` and clears `vault.lockout.json`, identical to `unlock_internal`.

#### 3.1.2 Exact IPC Contracts & Types (FR-1)

Add to `IPC_INVOKE` in [src/shared/ipc.ts](file:///src/shared/ipc.ts), handled in [crates/aether-app/src/browser/ipc_vault.rs](file:///crates/aether-app/src/browser/ipc_vault.rs), wired in `src/renderer/src/services/nativeTransport.ts`, and mirrored in `src/renderer/src/services/previewFallback.ts`:

| Channel Constant | Wire String | Arguments | Return Payload (`TypeScript` / Rust `camelCase`) | Dispatch Mode |
| :--- | :--- | :--- | :--- | :--- |
| `IPC_INVOKE.VAULT_HELLO_STATUS` | `'vault:hello-status'` | `()` | `VaultHelloStatus` | Immediate |
| `IPC_INVOKE.VAULT_HELLO_ENABLE` | `'vault:hello-enable'` | `(masterPassword?: string)` | `VaultHelloStatus` | Deferred (`vault_kdf_lock` worker) |
| `IPC_INVOKE.VAULT_HELLO_DISABLE` | `'vault:hello-disable'` | `()` | `VaultHelloStatus` | Immediate |
| `IPC_INVOKE.VAULT_UNLOCK_HELLO` | `'vault:unlock-hello'` | `()` | `boolean` (plus emits `event:vault-status`) | Deferred (`vault_kdf_lock` worker) |

**TypeScript & Rust Shared Models (`src/shared/security-types.ts` & `crates/aether-core/src/models/security.rs`):**
```ts
export type VaultHelloUnavailableReason =
  | 'unsupported-os'
  | 'not-configured'
  | 'vault-uninitialized'
  | 'vault-v1-migration-required'
  | 'locked-out';

export interface VaultHelloStatus {
  available: boolean;
  enabled: boolean;
  biometricType?: 'windows-hello' | 'pin-or-credential' | 'none';
  unavailableReason?: VaultHelloUnavailableReason;
  clearOnLock?: boolean;
}
```
And extend `VaultStatus` (backward-compatible optional fields):
```ts
export interface VaultStatus {
  initialized: boolean;
  unlocked: boolean;
  entryCount: number;
  usesSafeStorage: boolean;
  autoLockMinutes: number;
  failedAttempts?: number;
  lockedUntil?: number | null;
  helloAvailable?: boolean;
  helloEnabled?: boolean;
}
```

#### 3.1.3 UI Controls (`VaultUnlockScreen.tsx` & `VaultPage.tsx`)
1. **[src/renderer/src/components/vault/VaultUnlockScreen.tsx](file:///src/renderer/src/components/vault/VaultUnlockScreen.tsx):**
   - Add props: `helloStatus?: VaultHelloStatus`, `onUnlockHello?: () => Promise<boolean>`.
   - When `!isSetup && helloStatus?.available && helloStatus?.enabled`:
     - Render a secondary high-contrast Aura Glass button `"Unlock with Windows Hello"` (`t('vault.unlockHelloBtn')`) with `Fingerprint` / `ShieldCheck` icon below or alongside `"Unlock Vault"`.
     - Disabled when `busy || lockoutSecs > 0`.
     - Clicking invokes `onUnlockHello()`; on cancellation or failure, focuses the Master Password input and displays the localized fallback error (`t('vault.helloFailedFallback')` or lockout countdown `t('vault.lockedOut', { secs })`).
2. **[src/renderer/src/components/pages/VaultPage.tsx](file:///src/renderer/src/components/pages/VaultPage.tsx):**
   - Fetch `api.vault.helloStatus()` inside `loadVault()` and refresh on `IPC_EVENTS.VAULT_STATUS`.
   - In the unlocked Vault header controls (next to `autoLockMinutes` selector and `Change Master Password` button), render a Windows Hello status/toggle pill (`t('vault.helloEnable')` / `t('vault.helloDisable')`) when `helloStatus.available` is `true` (and an informative disabled tooltip when `helloStatus.available` is `false`).
   - Enabling triggers OS Hello verification first, seals the active session's `derived_key` with DPAPI + vault identity entropy, writes `vault.hello.json`, and displays a confirmation toast (`t('vault.helloEnabledToast')`). Disabling deletes `vault.hello.json` and shows `t('vault.helloDisabledToast')`.
   - Changing master password (`VaultChangePasswordModal.tsx` flow) automatically updates `helloStatus` to `enabled: false` and informs the user that Windows Hello was cleared for security.

---

### 3.2 FR-2: Zero-Knowledge End-to-End Encrypted (E2EE) Sync Engine

#### 3.2.1 Crate & Dependency Layout (`crates/aether-core/src/sync.rs`)
- Promote `aes-gcm = { version = "0.10", features = ["zeroize"] }`, `scrypt = "0.11"`, `rand = "0.8"`, and `hkdf = "0.12"` (or implement RFC 5869 HKDF-SHA256 cleanly atop `sha2` + HMAC-SHA256) in workspace [Cargo.toml](file:///Cargo.toml) and add them to [crates/aether-core/Cargo.toml](file:///crates/aether-core/Cargo.toml).
- Create `crates/aether-core/src/sync.rs` and export `pub mod sync;` in [crates/aether-core/src/lib.rs](file:///crates/aether-core/src/lib.rs).
- Reuse `aether_core::net::is_ssrf_blocked_ip` and `aether_core::secrets::{encrypt_secret, decrypt_secret}` — never duplicate SSRF or DPAPI logic.

#### 3.2.2 Zero-Knowledge Cryptography & Versioned AAD Envelope
1. **Sync Root Secret & Key Hierarchy:**
   - User configures either a **Sync Passphrase** (minimum 12 characters, enforced in Rust & UI) or generates a **256-bit Recovery Secret** (32-byte `OsRng`, Base32/hex formatted with checksum).
   - **KDF (`scrypt`):** Derive a 32-byte `Zeroizing<[u8; 32]>` Root Key (`sync_root_key`) from the passphrase/recovery secret and a 32-byte `OsRng` `sync_salt` (`log_n = 17` / `N = 131,072`, `r = 8`, `p = 1` in production; `log_n = 12` under `#[cfg(test)]`). Enforce identical `validate_scrypt_params` bounds as `aether-vault` (`log_n 12..=18`, `r 1..=8`, `p 1..=4`, `MAX_SCRYPT_MEM_BYTES = 256 MiB`, `salt >= 16` bytes) before allocating.
   - **Subkey Expansion (`HKDF-SHA256`, RFC 5869):**
     - `enc_key = HKDF-Expand(PRK = HKDF-Extract(salt = sync_salt, IKM = sync_root_key), info = "aether-sync:v1:aes-256-gcm", L = 32)`
     - `mac_key = HKDF-Expand(PRK, info = "aether-sync:v1:envelope-mac", L = 32)`
     - `endpoint_auth_id = HKDF-Expand(PRK, info = "aether-sync:v1:byos-namespace-id", L = 16)` (hex-encoded opaque namespace identifier so the BYOS server routes the user's ciphertext bucket without ever learning the passphrase or plaintext identity).
   - **Local Secret Storage:** On Windows, the derived `sync_root_key` (or passphrase-derived key material) may be persisted locally sealed with Windows DPAPI (`dpapi:v1:` via `aether_core::secrets::encrypt_secret`) inside `sync.state.json` so background sync runs without re-prompting on every browser launch, and is wiped immediately on `sync:disconnect` or `security:panic-burn`.

2. **Versioned AAD-Protected Encrypted Envelope (`SyncEnvelope`):**
   ```rust
   #[derive(Debug, Clone, Serialize, Deserialize)]
   #[serde(rename_all = "camelCase")]
   pub struct SyncEnvelope {
       pub version: u32,               // = 1
       pub namespace_id: String,       // 32-hex HKDF-derived opaque ID
       pub device_id: String,          // UUID v4 per profile
       pub revision: u64,              // Monotonic bundle revision
       pub created_at_ms: u64,
       pub kdf: SyncKdfMeta,           // algorithm="scrypt", salt(b64), log_n, r, p, key_len=32
       pub nonce: String,              // Base64 12-byte OsRng AES-256-GCM nonce
       pub ciphertext: String,         // Base64 AES-256-GCM ciphertext + 16B tag of compressed SyncSnapshot
       pub integrity_mac: String,      // Base64 HMAC-SHA256 over canonical header + nonce + ciphertext
   }
   ```
   - **Canonical AAD (`build_sync_aad`):**
     `format!("aether-sync:v{version}:{namespace_id}:{device_id}:{revision}:{created_at_ms}").into_bytes()`
   - **Size & DoS Bounds:** Reject envelopes larger than `MAX_SYNC_BUNDLE_BYTES = 32 * 1024 * 1024` (32 MiB) and validate `kdf` bounds and `integrity_mac` (constant-time comparison) **before** running AES-256-GCM decryption.

#### 3.2.3 Synced Collections & Sanitization Rules
Four collections from `crates/aether-core/src/models/` are included in `SyncSnapshot`:

| Collection | Source Model & File | Inclusion & Sanitization Rules |
| :--- | :--- | :--- |
| **`Bookmarks`** | `Bookmark` (`models/data.rs`, `bookmarks.json`) | Syncs `id`, `title`, `url`, `folder`, `created_at`, optional `favicon`. Rejects unsafe URI schemes via `aether_shield::threat` allowlist on import. |
| **`Settings`** | `BrowserSettings` (`models/settings.rs`, `settings.json`) | Syncs user preferences (`theme`, `accentId`, `language`, `chromeStyle`, `eco`, `shield`, `searchEngine`, `customSearchEngines`, `ntpWidgets`, `sidebarApps`, `aiProvider`, `aiEndpoint`, `aiModel`, etc.). **Explicitly strips** `aiApiKey` (`dpapi:v1:` secrets), local OS download/import paths, and `sync` endpoint credentials so local secrets never leak across devices. |
| **`Workspaces`** | `Workspace` (`models/tabs.rs`, `workspaces.json`) | Syncs non-private workspaces (`!w.is_private`: `id`, `name`, `icon`, `color`, `partition`, `strict_isolation`, `theme_override`, `accent_override`). **Strictly excludes** `is_private == true` ephemeral workspaces. |
| **`ReadingList`** | `ReadingListItem` (`models/data.rs`, `reading-list.json`) | Syncs `id`, `url`, `title`, `added_at`, `is_read`, optional `favicon`. |

#### 3.2.4 Deterministic LWW + Tombstone Conflict Resolution
Each item in each collection is wrapped in a `SyncRecord<T>`:
```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRecord<T> {
    pub id: String,
    pub updated_at: u64,
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<u64>,
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<T>,
}
```
**Deterministic Total-Order Merge (`merge_record(local, remote)`):**
1. Compute `eff_ts(r) = r.updated_at.max(r.deleted_at.unwrap_or(0))`.
2. **Timestamp dominance:** If `local.eff_ts != remote.eff_ts`, the record with strictly greater `eff_ts` wins.
3. **Deterministic tie-breaker (when `local.eff_ts == remote.eff_ts`):**
   - Compare `(r.deleted, &r.device_id, canonical_payload_sha256(r))` lexicographically (`true > false` so simultaneous delete/tombstone wins over edit, then higher `device_id`, then payload hash).
   - This guarantees **commutativity** (`merge(A, B) == merge(B, A)`), **associativity**, and **idempotency** (`merge(A, A) == A`) across any sync order.
4. **Settings Field/Section LWW:** `Settings` uses `id = "browser-settings-v1"` with per-field timestamps (`HashMap<String, u64>` field clock) or section-level LWW records (`appearance`, `shield`, `search`, `eco`, `sidebar`) so changing `theme` on Desktop A and `searchEngine` on Laptop B preserves both changes without clobbering.
5. **Tombstone Retention & GC:** Tombstones (`deleted: true`) are retained for `TOMBSTONE_TTL_MS = 30 * 24 * 60 * 60 * 1000` (30 days) before garbage collection so offline devices converge cleanly.

#### 3.2.5 Transport Modes: Local Bundle & Optional BYOS HTTPS Endpoint
1. **Local Encrypted Sync Bundle Export / Import:**
   - Export writes a self-contained `SyncEnvelope` JSON file (`.aethersync`) atomically (`write_bytes_atomic`) to a user-selected path.
   - Import reads and validates (`<= 32 MiB`, valid `SyncKdfMeta`, valid `integrity_mac`, valid AES-256-GCM tag + AAD), merges via `merge_snapshot`, persists updated `bookmarks.json`, `settings.json`, `workspaces.json`, and `reading-list.json`, and emits `event:settings-updated` / `event:workspaces-updated` / `event:sync-status-updated`.
2. **Optional BYOS (Bring-Your-Own-Server) HTTPS Endpoint:**
   - **SSRF & Scheme Guard (`validate_sync_endpoint_url`):**
     - Require `https://` scheme exclusively (reject `http://`, `file://`, `javascript:`, userinfo `user:pass@host`, non-standard control chars).
     - Resolve DNS via `std::net::ToSocketAddrs` **immediately before dialing** and validate EVERY resolved `IpAddr` through `aether_core::net::is_ssrf_blocked_ip(ip)` (blocking loopback, RFC 1918, CGNAT `100.64.0.0/10`, link-local/cloud metadata `169.254.169.254` / `100.100.100.200`, IPv4-mapped, NAT64 `64:ff9b::/96`, 6to4 `2002::/16`, Teredo `2001:0000::/32`).
     - Pin connection to validated `SocketAddr` (preventing TOCTOU DNS rebinding) with `redirects(0)` (zero open-redirect SSRF) and `15 s` timeout, honoring `AppRuntime::active_http_proxy_url()` when `aether-tunnel` is active.
   - **BYOS Wire Protocol:**
     - `GET {endpoint}/v1/sync/{namespace_id}` (with optional `Authorization: Bearer <token>`, where `<token>` is stored DPAPI-encrypted in `sync.state.json`) -> returns `SyncEnvelope` + `ETag`.
     - `PUT {endpoint}/v1/sync/{namespace_id}` (with `If-Match: {etag}` when updating existing remote state; on `412 Precondition Failed`, automatically pull -> merge -> re-encrypt -> retry up to 3 attempts).
   - **Zero-Knowledge Guarantee:** The BYOS endpoint sees only `namespace_id`, `ETag`, and `SyncEnvelope` ciphertext.

#### 3.2.6 Sync IPC Channels & UI (`ipc_sync.rs` + `SyncSection.tsx`)

Create `crates/aether-app/src/browser/ipc_sync.rs` and wire into `BrowserEngine` ([crates/aether-app/src/browser/mod.rs](file:///crates/aether-app/src/browser/mod.rs) & [crates/aether-app/src/browser/ipc_router.rs](file:///crates/aether-app/src/browser/ipc_router.rs)), [src/shared/ipc.ts](file:///src/shared/ipc.ts), `nativeTransport.ts`, and `previewFallback.ts`:

| Channel Constant | Wire String | Arguments | Return / Event Payload | Dispatch Mode |
| :--- | :--- | :--- | :--- | :--- |
| `IPC_INVOKE.SYNC_GET_STATUS` | `'sync:get-status'` | `()` | `SyncStatus` | Immediate |
| `IPC_INVOKE.SYNC_SETUP_KEY` | `'sync:setup-key'` | `(passphraseOrSecret: string, isRecoverySecret?: boolean)` | `SyncSetupResult` (incl. `recoverySecret` on new setup) | Deferred (worker) |
| `IPC_INVOKE.SYNC_CONFIGURE` | `'sync:configure'` | `(config: SyncConfigPatch)` | `SyncStatus` | Immediate |
| `IPC_INVOKE.SYNC_EXPORT_BUNDLE` | `'sync:export-bundle'` | `(filePath: string, passphrase?: string)` | `SyncOperationResult` | Deferred (worker) |
| `IPC_INVOKE.SYNC_IMPORT_BUNDLE` | `'sync:import-bundle'` | `(filePath: string, passphrase?: string)` | `SyncOperationResult` | Deferred (worker) |
| `IPC_INVOKE.SYNC_RUN_NOW` | `'sync:run-now'` | `()` | `SyncOperationResult` | Deferred (worker) |
| `IPC_INVOKE.SYNC_DISCONNECT` | `'sync:disconnect'` | `(wipeLocalState?: boolean)` | `SyncStatus` | Immediate |
| `IPC_EVENTS.SYNC_STATUS_UPDATED` | `'event:sync-status-updated'` | Push event | `SyncStatus` | Rust -> Renderer |

**UI Integration (`src/renderer/src/components/settings/SyncSection.tsx` & `SettingsPage.tsx`):**
- Add `'sync'` to `SettingsSection` and `VALID_SETTINGS_SECTIONS` in [SettingsPage.tsx](file:///src/renderer/src/components/pages/SettingsPage.tsx#L76-L97), lazily loading `SyncSection`.
- `SyncSection.tsx` displays:
  1. **Zero-Knowledge Key Setup / Recovery Secret Card:** Create Sync Passphrase (min 12 chars + `PasswordStrengthMeter`), copy/reveal generated 256-bit Recovery Secret, or Disconnect/Reset Sync Key.
  2. **Selective Collection Toggles:** Independent toggles for `Bookmarks`, `Settings`, `Workspaces`, and `Reading List`, with explicit security badge confirming `"Passwords & Private tabs are never synced"`.
  3. **Local Encrypted Bundle Card:** `"Export Encrypted Bundle (.aethersync)"` and `"Import Encrypted Bundle"` buttons (native file picker / path + optional one-time transfer passphrase).
  4. **Optional BYOS HTTPS Endpoint Card:** HTTPS URL input (validates `https://` client-side + SSRF validation in Rust), optional Bearer Token password field, `"Sync Now"` button, last sync timestamp, and conflict/error status banner.

---

### 3.3 FR-3: Adversarial Fuzzing & Property-Based Security Regression Suite

#### 3.3.1 `fuzz/` `cargo-fuzz` Targets (Continuous Local / Linux Sanitizer Fuzzing)
Create an isolated fuzz crate at `fuzz/Cargo.toml` (explicitly **not** listed in root [Cargo.toml](file:///Cargo.toml) `[workspace.members]` so `cargo test --workspace` and `cargo clippy --workspace` on stable Windows MSVC never attempt to compile `libfuzzer-sys` / ASan):

| Target File (`fuzz/fuzz_targets/`) | Crates & Entrypoints Exercised | Security Invariants Asserted |
| :--- | :--- | :--- |
| **`fuzz_omnibox.rs`** | `aether_core::omnibox::{resolve_omnibox_input, resolve_omnibox_input_with_custom, evaluate_safe_math, build_omnibox_suggestions_with_workspace}` | Zero panics, zero stack overflow on nested parens/math operators, never emits `javascript:` / `vbscript:` / `file:` / `data:text/html` from untrusted inputs, `evaluate_safe_math` returns `None` or finite bounded decimal without `NaN`/`Inf`/OOM. |
| **`fuzz_net_ssrf.rs`** | `aether_core::net::{is_ssrf_blocked_ip, is_blocked_ip, is_blocked_ipv4, is_blocked_ipv6, extract_embedded_ipv4, public_suffix_for_host, registrable_domain}` & `aether_tunnel::security::{parse_connect_target, parse_http_proxy_target, is_valid_hostname, is_cloud_metadata_target, validate_custom_doh_url}` | Zero panics on arbitrary IPv4/IPv6/URL/host byte strings; any parsed IPv6 embedding a blocked IPv4 (`::ffff:127.0.0.1`, NAT64 `64:ff9b::`, 6to4 `2002::`, Teredo `2001:0000::`) ALWAYS returns `is_ssrf_blocked_ip == true`; `validate_custom_doh_url` never accepts non-HTTPS or blocked IP literals. |
| **`fuzz_shield_threat.rs`** | `aether_shield::threat::{ShieldEngine::check_main_frame_threat, ShieldEngine::is_url_allowed, ShieldEngine::sanitize_url_with_count, is_valid_view_source_url, is_safe_local_file_url}` | Zero panics on malformed punycode (`xn--`), mixed-script Unicode homographs, oversized query strings, and control bytes; `is_url_allowed` fails closed on dangerous protocols; `sanitize_url_with_count` preserves OAuth `code`/`state`/`redirect_uri` while stripping tracking params safely. |
| **`fuzz_vault_envelope.rs`** | `aether_vault` (`PersistedVaultFile` / `PersistedLockoutState` deserialization, `validate_kdf_meta`, `unlock`) & `aether_core::sync` (`SyncEnvelope` deserialization, KDF validation, MAC + GCM decrypt) | Zero panics and zero OOM allocations on adversarial JSON/Base64 inputs (`log_n > 18`, `r > 8`, `p > 4`, memory product `> 256 MiB`, short/empty salt, truncated GCM tags, duplicate entry IDs); tampered ciphertext/AAD/MAC ALWAYS fails authentication cleanly. |

#### 3.3.2 Deterministic Corpus & Property-Based Regression Suite in `cargo test --workspace`
Because [.github/workflows/ci.yml](file:///C:/Users/Lenovo/.gemini/antigravity/worktrees/e51f6532-8384-4bad-b680-8f908ce1ea0e/swarm-prd-v28-sec-f0b3ed46/.github/workflows/ci.yml) runs on `windows-latest` with the **stable** Rust toolchain (`dtolnay/rust-toolchain` `stable`, running `cargo fmt --all -- --check`, `cargo audit`, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`), adversarial fuzz coverage MUST run deterministically without `nightly`:
1. **Committed Regression Seed & Crash Corpus (`fuzz/corpus/<target>/`):**
   - Store curated adversarial seed inputs (CVE-style IPv4/IPv6 obfuscations, IDN homographs, math depth bombs, malformed `vault.enc.json` / `SyncEnvelope` KDF bombs) under `fuzz/corpus/{fuzz_omnibox,fuzz_net_ssrf,fuzz_shield_threat,fuzz_vault_envelope}/`.
2. **Workspace Integration Property & Corpus Tests (`cargo test --workspace`):**
   - Add `proptest = "1"` (dev-dependency only, zero release binary size impact!) to `crates/aether-core/Cargo.toml`, `crates/aether-shield/Cargo.toml`, `crates/aether-tunnel/Cargo.toml`, and `crates/aether-vault/Cargo.toml`.
   - Create integration test suites:
     - `crates/aether-core/tests/adversarial_regression.rs` (runs all `fuzz/corpus/fuzz_omnibox/*` & `fuzz_net_ssrf/*` inputs + `proptest` invariants for SSRF IPv4/IPv6 transition prefixes, `omnibox` math/URL safety, and `sync` LWW commutativity/associativity/idempotency + envelope tamper rejection).
     - `crates/aether-shield/tests/adversarial_threat.rs` (runs all `fuzz/corpus/fuzz_shield_threat/*` + `proptest` punycode/protocol/query-sanitizer invariants).
     - `crates/aether-vault/tests/adversarial_envelope.rs` (runs all `fuzz/corpus/fuzz_vault_envelope/*` + `proptest` KDF-DoS bounds, AAD swap, MAC truncation, and Hello lockout invariants).
   - **Zero CI Toolchain Drift:** [.github/workflows/ci.yml](file:///C:/Users/Lenovo/.gemini/antigravity/worktrees/e51f6532-8384-4bad-b680-8f908ce1ea0e/swarm-prd-v28-sec-f0b3ed46/.github/workflows/ci.yml) already executes `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` on every push and PR; these deterministic tests automatically enforce adversarial regression coverage on every build with zero nightly compiler dependency.

---

## 4. Threat Model, Cryptographic Spec, and Key Lifecycle

### 4.1 Extended STRIDE Threat Analysis (v2.8 Surface)

| Threat | Attack Vector | v2.8 Mitigation & Enforcement |
| :--- | :--- | :--- |
| **Spoofing / Cross-Profile Replay** | Attacker copies `vault.hello.json` from another Windows profile or swaps `vault.enc.json` (`kdf.salt` changed) to unlock with stale Hello blob. | DPAPI `p_optional_entropy` binds to `SHA-256("aether-vault:hello-dpapi-v1:" \|\| kdf.salt \|\| canonical_profile_dir)`. Unsealed payload checks `vault_salt_sha256` + `VERIFIER_AAD` + `integrity_mac`. Any master password change or reset deletes `vault.hello.json`. |
| **Bypassing Brute-Force Lockout via Hello** | Attacker spams `vault:unlock-hello` after 4 failed password attempts, or manipulates `vault.lockout.json`. | `vault:unlock-hello` checks `check_lockout` **before** OS prompt, shares `vault.lockout.json` (`compute_lockout_mac`), increments `failed_attempts` on auth/unseal failure, and locks both Hello and Master Password at `>= 5` failures. |
| **Tampering / Downgrade on Sync Envelope** | Malicious BYOS server or MITM alters `SyncEnvelope.kdf.log_n = 28` (OOM DoS), swaps ciphertexts between revisions/namespaces, or truncates `SyncSnapshot`. | `validate_scrypt_params` enforces `log_n 12..=18`, `r 1..=8`, `p 1..=4`, `<= 256 MiB`, `salt >= 16 B`, and `<= 32 MiB` bundle cap before KDF/alloc. `integrity_mac` (HMAC-SHA256) and AES-256-GCM AAD bind `version`, `namespace_id`, `device_id`, `revision`, and `created_at_ms`. |
| **SSRF / DNS Rebinding via BYOS Endpoint** | Malicious sync URL points to `https://169.254.169.254`, `https://[::ffff:127.0.0.1]`, `https://64:ff9b::10.0.0.1`, or resolves via DNS rebinding to LAN IP. | Pre-dial DNS resolution validates every IP against `aether_core::net::is_ssrf_blocked_ip`, dials pinned `SocketAddr`, disables HTTP redirects (`redirects(0)`), and enforces HTTPS only. |
| **Secret Leakage in Sync or RAM** | `aiApiKey`, `vault.enc.json`, Private workspace tabs, or decrypted Hello keys leak into sync blobs or linger in heap memory. | Sync serializer explicitly omits `aiApiKey`, `vault.*`, `history.json`, and `is_private` workspaces. All key material uses `Zeroizing<[u8; 32]>` and `LocalBlobGuard` (`zeroize_on_drop: true`) wiped on `lock()` / `Drop`. |
| **Parser Panic / OOM / ReDoS** | Crafted Omnibox expression, malformed IPv6 transition address, homograph punycode URL, or corrupt Vault JSON crashes host `aether-browser.exe`. | Covered by 4 `cargo-fuzz` targets + deterministic corpus & `proptest` suites running in `cargo test --workspace`. |

### 4.2 Cryptographic Parameters & Key Lifecycle

| Artifact / Secret | Algorithm & Parameters | Domain Separation / AAD | Persistence & Wipe Lifecycle |
| :--- | :--- | :--- | :--- |
| **`vault.hello.json`** | Windows DPAPI (`CryptProtectData` with `CRYPTPROTECT_UI_FORBIDDEN`) | `entropy = SHA-256("aether-vault:hello-dpapi-v1:" \|\| salt \|\| profile_dir)` | Created on `vault:hello-enable`. Unsealed in RAM into `Zeroizing<[u8; 32]>` only after OS consent; RAM wiped on `lock()`/`Drop`. File deleted on `vault:hello-disable`, `change_master_password`, `reset_vault`, `panic-burn`, or `clearHelloOnLock`. |
| **Sync Root Key (`sync_root_key`)** | `scrypt` (`log_n = 17` prod / `12` test, `r = 8`, `p = 1`, 32B `OsRng` salt) | N/A (32B key) | Derived on setup/import. Optionally cached locally via DPAPI (`dpapi:v1:`) in `sync.state.json`; wiped on `sync:disconnect` / `panic-burn`. |
| **Sync Subkeys (`enc_key`, `mac_key`, `namespace_id`)** | `HKDF-SHA256` (RFC 5869) over `sync_root_key` + `sync_salt` | `info`: `aether-sync:v1:aes-256-gcm`, `aether-sync:v1:envelope-mac`, `aether-sync:v1:byos-namespace-id` | Derived ephemeral `Zeroizing<[u8; 32]>` per sync operation; dropped & zeroized immediately after bundle encrypt/decrypt. |
| **`SyncEnvelope` Ciphertext** | AES-256-GCM (12B `OsRng` nonce + 16B tag) + HMAC-SHA256 | AAD: `aether-sync:v1:{namespace_id}:{device_id}:{revision}:{created_at_ms}` | Local `.aethersync` file (`write_bytes_atomic`) or opaque BYOS HTTPS blob. |

---

## 5. Architecture & Dataflow Diagrams

### 5.1 Windows Hello Unlock & Lockout Gate Flow (FR-1)

```mermaid
flowchart LR
    UI["VaultUnlockScreen.tsx\nClick 'Unlock with Windows Hello'"] --> IPC["IPC 'vault:unlock-hello'\n(ipc_vault.rs)"]
    IPC --> KDF["Acquire vault_kdf_lock"]
    KDF --> LOCKOUT{"check_lockout()\nfailedAttempts >= 5?"}
    LOCKOUT -- "Yes (Locked Out)" --> ERR_LOCK["Return lockout error\nNo OS prompt shown"]
    LOCKOUT -- "No" --> OS["WinRT UserConsentVerifier /\nCredUIPromptForWindowsCredentialsW"]
    OS -- "Canceled" --> KEEP_LOCK["Keep Vault Locked\n(Do not increment failures)"]
    OS -- "Auth Error" --> FAIL_REC["record_failed_attempt()\nUpdate vault.lockout.json"]
    OS -- "Verified" --> DPAPI["CryptUnprotectData\n(entropy bound to vault salt + path)"]
    DPAPI -- "Fail / Salt Mismatch" --> FAIL_REC
    DPAPI -- "Success" --> VERIFY{"Verify vault.enc.json\nVerifier AAD + HMAC-SHA256"}
    VERIFY -- "Tampered" --> FAIL_REC
    VERIFY -- "Valid" --> UNLOCK["Decrypt entries into VaultSession\nClear lockout & zeroize temp buffers"]
    FAIL_REC --> FALLBACK["Emit event:vault-status\nFallback to Master Password input"]
    UNLOCK --> READY["Emit event:vault-status (unlocked: true)\nLoad entries in VaultPage.tsx"]
```

### 5.2 Zero-Knowledge E2EE Sync & Conflict Resolution Dataflow (FR-2)

```mermaid
flowchart TD
    SRC["Local Stores (aether-core::storage)\nBookmarks | Settings (no aiApiKey) | Workspaces (non-private) | ReadingList"] --> SNAP["Build Local SyncSnapshot\nwith SyncRecord timestamps & tombstones"]
    PASS["User Passphrase / Recovery Secret"] --> KDF["scrypt (log_n=17, r=8, p=1)\n+ HKDF-SHA256 subkeys"]
    KDF --> ENC["enc_key (AES-256-GCM)\nmac_key (HMAC-SHA256)\nnamespace_id (opaque ID)"]

    MODE{"Sync Transport Mode"}
    MODE -- "Local Bundle" --> FILE["Import / Export .aethersync\n(<= 32 MiB, atomic write)"]
    MODE -- "BYOS HTTPS" --> SSRF{"aether_core::net::is_ssrf_blocked_ip\nHTTPS + DNS-pinned + redirects(0)"}
    SSRF -- "Blocked IP / Non-HTTPS" --> REJECT["Reject Endpoint (SSRF Error)"]
    SSRF -- "Safe Public HTTPS" --> HTTP["GET / PUT /v1/sync/{namespace_id}\n(ETag / If-Match optimistic lock)"]

    FILE --> VERIFY_ENV["Validate KDF bounds (<= 256 MiB)\nVerify HMAC-SHA256 + GCM AAD"]
    HTTP --> VERIFY_ENV
    ENC --> VERIFY_ENV
    VERIFY_ENV --> MERGE["Deterministic LWW + Tombstone Merge\n(eff_ts, tie-break: deleted > deviceId > hash)"]
    SNAP --> MERGE
    MERGE --> PERSIST["Atomic write updated stores\nEmit event:sync-status-updated"]
```

---

## 6. Acceptance Criteria Checklist & Test Matrix

### 6.1 Acceptance Criteria Checklist

- **Out-of-Scope Enforcement:**
  - [ ] Zero Windows Code Signing / Authenticode / `signtool` / SmartScreen code or CI changes introduced in `v2.8`.
- **FR-1 (Windows Hello):**
  - [ ] `vault:hello-status`, `vault:hello-enable`, `vault:hello-disable`, `vault:unlock-hello` implemented in `ipc_vault.rs`, `src/shared/ipc.ts`, `nativeTransport.ts`, and `previewFallback.ts`.
  - [ ] `vault.hello.json` uses DPAPI (`CRYPTPROTECT_UI_FORBIDDEN`) with `p_optional_entropy` bound to `vault.enc.json` `kdf.salt` + profile path, and `PasswordVault` still verifies `VERIFIER_AAD` and `integrity_mac`.
  - [ ] `lock()` / auto-lock / `Drop` zeroizes all in-memory keys; `vault:hello-disable`, `change_master_password`, `reset_vault`, and `security:panic-burn` delete `vault.hello.json` from disk.
  - [ ] 5-fail lockout (`vault.lockout.json`) blocks `vault:unlock-hello` before OS consent prompt, increments on auth/unseal failure (not on user Cancel), and locks both unlock paths uniformly.
  - [ ] `VaultUnlockScreen.tsx` and `VaultPage.tsx` render Hello unlock, enrollment/disable toggle, and seamless Master Password fallback.
- **FR-2 (Zero-Knowledge E2EE Sync):**
  - [ ] `crates/aether-core/src/sync.rs` implements `scrypt` + HKDF-SHA256 + AES-256-GCM + AAD + HMAC-SHA256 `SyncEnvelope` v1 with `<= 256 MiB` KDF memory cap and `<= 32 MiB` bundle size cap.
  - [ ] Deterministic LWW + Tombstone merge is verified commutative, associative, and idempotent across `Bookmarks`, `Settings`, `Workspaces`, and `ReadingList`.
  - [ ] `aiApiKey`, `vault.*`, `history.json`, `downloads.json`, and `is_private == true` workspaces are strictly excluded from `SyncSnapshot`.
  - [ ] BYOS HTTPS client enforces `https://`, pre-dial DNS resolution with `aether_core::net::is_ssrf_blocked_ip`, `redirects(0)`, DPAPI-encrypted bearer token, and `ETag`/`If-Match` retry.
  - [ ] `crates/aether-app/src/browser/ipc_sync.rs`, `ipc_router.rs`, and `src/renderer/src/components/settings/SyncSection.tsx` wired cleanly into `SettingsPage.tsx`.
- **FR-3 (Fuzzing & Property Regression):**
  - [ ] `fuzz/Cargo.toml` + 4 targets (`fuzz_omnibox`, `fuzz_net_ssrf`, `fuzz_shield_threat`, `fuzz_vault_envelope`) + `fuzz/corpus/<target>/` seeds committed without breaking root Cargo workspace on Windows MSVC.
  - [ ] Deterministic corpus + `proptest` suites execute cleanly inside `cargo test --workspace` on `windows-latest` stable toolchain.
- **Parity & Localization:**
  - [ ] All new UI strings in `VaultUnlockScreen.tsx`, `VaultPage.tsx`, and `SyncSection.tsx` added across all 5 locales (`tr`, `en`, `de`, `fr`, `es`) with identical key sets and interpolation placeholders.

### 6.2 Verification & Test Matrix

| Verification Layer | Command / Test Suite | What It Validates |
| :--- | :--- | :--- |
| **Rust Unit & Property/Corpus Regression** | `cargo test --workspace` | Vault Hello DPAPI/entropy/lockout/zeroize tests; `aether-core::sync` KDF/AAD/LWW CRDT/SSRF tests; all 4 `fuzz/corpus/*` + `proptest` adversarial suites (`omnibox`, `net` SSRF, `shield` threat/IDN, `vault` & `sync` envelopes). |
| **Rust Format, Lint & Supply Chain** | `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo audit` | Matches `.github/workflows/ci.yml` exact release/verify gates with zero warnings or vulnerable crates. |
| **IPC <-> Rust Bidirectional Parity** | `pnpm test -- tests/ipc-rust-parity.test.ts` | Verifies every new `vault:hello-*` / `vault:unlock-hello` / `sync:*` channel in `IPC_INVOKE`, `event:sync-status-updated` in `IPC_EVENTS`, Rust handlers in `ipc_vault.rs`/`ipc_sync.rs`, `nativeTransport.ts`, and `previewFallback.ts` method parity. |
| **5-Locale i18n Parity** | `pnpm test -- tests/i18n-parity.test.ts` | Verifies 100% key and placeholder parity across `tr`, `en`, `de`, `fr`, `es` for every `t("vault.*")` and `t("sync.*")` key used in TSX. |
| **Frontend UI, Typecheck & Build** | `pnpm typecheck`; `pnpm build:renderer`; `pnpm test` | Verifies `VaultUnlockScreen.tsx`, `VaultPage.tsx`, `SyncSection.tsx`, `SettingsPage.tsx` rendering, fallback flows, and Vitest suite. |
| **Optional Linux `cargo-fuzz` Soak** | `cargo +nightly fuzz run <target> -- -max_total_time=60` | Manual/Linux sanitizer soak testing against the 4 `fuzz/fuzz_targets/*.rs` harnesses (not required in Windows CI). |
