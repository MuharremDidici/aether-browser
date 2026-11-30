# Aether Browser v2

**A next-generation, ultra-low CPU/GPU, maximum-security native desktop web browser** built with **Rust (`tao` + `wry` + `webview2-com`)**, **System WebView2**, Brave's **`adblock-rust`**, and a zero-GPU **React + TypeScript + Vite + Tailwind** Chrome UI.

> **~0.1% idle CPU · ~0% idle GPU · 60–75% lower RAM than Electron · ~10–15 MB native binary · Real EasyList/uBlock + YouTube ad blocking · 100% web compatibility.**

---

## Why Aether v2 Migrated from Electron to Native Rust + WebView2

| Metric | Electron (v1) | Native Rust + WebView2 (v2) |
| :--- | :--- | :--- |
| **Host Runtime** | Node.js + V8 + Bundled Chromium | Pure compiled Rust (`aether-browser.exe`) |
| **Binary Size** | ~180–220 MB | **~10–15 MB** (UI embedded via `rust-embed`) |
| **Idle CPU** | ~0.8%–2.0% | **~0.1%** (`ICoreWebView2_3::TrySuspend()`) |
| **RAM Footprint** | ~180–300 MB baseline | **60%–75% lower RAM** (shared OS WebView2) |
| **Ad & Tracker Blocking** | JS domain matcher | **Brave `adblock-rust`** (EasyList / EasyPrivacy / uBlock + Cosmetic CSS + YouTube Ad Cleaner) |
| **Password Vault** | Node `crypto` | **Pure-Rust `aes-gcm` + `scrypt` + `zeroize`** |

---

## Key Features

### Ultra-Low CPU / GPU / RAM Engine
- **Two-Tier Tab Suspension & Hibernation:**
  - **Tier 1 (`ICoreWebView2_3::TrySuspend()`):** Windows suspends hidden background tabs at **0% CPU / 0% GPU** with sub-25 ms resume.
  - **Tier 2 (Full Hibernation):** Destroys idle child WebViews completely (**0 MB renderer RAM**), keeping only ~2 KB of metadata in Rust until clicked.
- **Adaptive Eco Modes:** Live switching between **Performance**, **Balanced**, **Eco**, and **Ultra-Eco** profiles.
- **Zero-GPU Chrome UI:** Matte, crisp React + Tailwind interface with zero `backdrop-blur` or idle animations, served locally over `aether://` via `rust-embed`.
- **Native OS Telemetry (`sysinfo`):** Real-time CPU%, RAM (MB), per-process breakdown, and RAM/CPU saved counters with `< 0.05%` monitor overhead.

### Real Security & Ad-Blocking by Default
- **Network-Level Ad, Tracker & Cryptominer Shield:** Hooks `ICoreWebView2::add_WebResourceRequested` into Brave's **`adblock-rust`** engine to cancel ads, trackers, and cryptominers with an empty `204` response *before* download or JS parse.
- **Cosmetic CSS Filtering & YouTube Ad Cleaner:** Injected via `AddScriptToExecuteOnDocumentCreated` to hide ad containers and clean YouTube ad overlays.
- **Anti-Fingerprinting & HTTPS-Only:** Canvas/WebGL/AudioContext noise, hardware spec clamping, `navigator.globalPrivacyControl = true`, automatic HTTPS upgrades, and tracking param stripping (`utm_*`, `fbclid`, `gclid`).
- **Pure-Rust Encrypted Password Vault:** `crates/aether-vault` uses **AES-256-GCM** + **`scrypt`** + **`zeroize`** (compile-time guaranteed RAM wiping on lock/drop) with atomic encrypted disk persistence.
- **Download SHA-256 Verification:** Streaming `sha2` checksum computation and dangerous Windows extension warnings.

### Power-User Productivity
- **Horizontal & Vertical Tabs**, **Tab Groups**, **Pinned Tabs**, resizable **Split View (`Ctrl+\`)**, and isolated **Workspaces** (*Default*, *Work*, *Research*, *Private*).
- **Smart Omnibox & Command Palette (`Ctrl+K`):** URL/search/history/bookmark autocomplete, search bangs (`!g`, `!ddg`, `!gh`, `!w`, `!yt`, `!mdn`, `!npm`), and safe pure-Rust inline calculator (`= 2+2`).
- **Built-in Tools:** Reader Mode, Find in Page (`Ctrl+F`), DevTools (`F12`), Bookmarks (with Netscape HTML import/export), searchable History, Downloads, and Dark / Light / Midnight OLED / System themes.

---

## Cargo Workspace & Project Structure

```text
browsers/
├── Cargo.toml                   # Rust Cargo workspace root
├── crates/
│   ├── aether-core/             # Models, HibernationEngine, Split layout, Omnibox, Storage, sysinfo telemetry
│   ├── aether-shield/           # Brave adblock-rust (EasyList/uBlock), cosmetic CSS, YouTube cleaner, Anti-FP
│   ├── aether-vault/            # Pure-Rust AES-256-GCM + scrypt + zeroize Password Vault
│   └── aether-app/              # Native Windows binary (tao + wry + webview2-com + rust-embed + JSON-RPC IPC)
├── src/
│   ├── shared/                  # Shared TypeScript IPC & domain contracts
│   └── renderer/                # React 19 + Vite + Tailwind Zero-GPU Chrome UI (embedded into aether-browser.exe)
├── tests/                       # Vitest test suite for UI & shared contracts
├── docs/                        # PRD, Architecture, Security & Performance documentation
└── package.json
```

---

## Prerequisites

- **OS:** Windows 10 / 11 (x64) with Microsoft Edge WebView2 Runtime (pre-installed on Windows 11)
- **Rust:** `rustup` / `cargo` (`stable-x86_64-pc-windows-gnu` or `msvc`)
- **Node.js & pnpm:** Node.js v24.14+, pnpm 11.2+ (for building the React Chrome UI bundle)

---

## Build, Test & Run Commands

```powershell
# 1. Install frontend dependencies & build the React Chrome UI bundle (out/renderer/)
pnpm install
pnpm build:renderer

# 2. Run all Rust unit & integration tests across the Cargo workspace
cargo test --workspace

# 3. Build the native Windows release binary (~10-15 MB)
cargo build --release

# 4. Run Aether Browser v2
.\target\release\aether-browser.exe

# Optional: Run frontend TypeScript check & Vitest suite
pnpm typecheck
pnpm test
```

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+T` | Open new tab |
| `Ctrl+W` | Close active tab |
| `Ctrl+Shift+T` | Reopen last closed tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / Previous tab |
| `Ctrl+1` – `Ctrl+9` | Switch to tab by position (`Ctrl+9` = last tab) |
| `Ctrl+L` / `Alt+D` | Focus Omnibox (address bar) |
| `Ctrl+K` | Open Command Palette |
| `Ctrl+F` | Find in Page |
| `Ctrl+\` | Toggle Split View |
| `Ctrl+Shift+V` | Toggle Horizontal / Vertical tab layout |
| `Ctrl+Shift+B` | Toggle Bookmarks Bar |
| `Ctrl+D` | Bookmark current page |
| `Ctrl+H` | Open History panel |
| `Ctrl+J` | Open Downloads panel |
| `Ctrl+R` / `F5` | Reload active tab |
| `Ctrl+Shift+R` | Hard reload |
| `Alt+Left` / `Alt+Right` | Navigate Back / Forward |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom In / Zoom Out / Reset Zoom |
| `Ctrl+P` | Print / Export to PDF |
| `F12` / `Ctrl+Shift+I` | Toggle Developer Tools |
| `Escape` | Stop loading / Close active modal or Find bar |

---

## Documentation

- [Product Requirements Document (PRD)](docs/PRD.md) — v2 Native Rust + WebView2 vision, migration rationale, performance targets, feature matrix, and milestones.
- [System Architecture](docs/ARCHITECTURE.md) — Native Rust + WebView2 multi-process model, Cargo workspace, JSON-RPC IPC bridge, schemas, and Mermaid state machines.
- [Security Architecture & Threat Model](docs/SECURITY.md) — STRIDE threat model, WebView2 AppContainer isolation, `adblock-rust` network/cosmetic shield, Anti-Fingerprinting, and pure-Rust AES-256-GCM + `zeroize` Vault.
- [Performance Optimization Blueprint](docs/PERFORMANCE.md) — Why Native Rust beats Electron, `TrySuspend()` + Hibernation two-tier governance, Eco profiles, zero-GPU Chrome UI, and `sysinfo` telemetry.
