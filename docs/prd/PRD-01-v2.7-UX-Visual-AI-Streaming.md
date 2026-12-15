# PRD-01: Aether Browser v2.7 — Perceived Speed, 120Hz Aura Glass Polish & Real-Window UI E2E Gate

**Document ID:** `PRD-01`  
**Target Milestone:** `v2.7.0` (built directly on verified `v2.6.8` baseline)  
**Status:** Proposed Specification  
**Owner:** UX, Chrome UI & Native Runtime Engineering  
**Platform:** Windows 10 / 11 (x64) · Native Rust (`aether-browser.exe`) + System WebView2 + React 19 / Vite 6  
**Prerequisite Baseline:** [docs/PRD.md](../PRD.md), [docs/ARCHITECTURE.md](../ARCHITECTURE.md), [docs/PERFORMANCE.md](../PERFORMANCE.md)

---

## 1. Executive Summary, Problem Statement & Measurable Goals

### 1.1 Executive Summary
Aether Browser **v2.6.8** established a lean native Rust + OS-shared WebView2 foundation (`17.33 MiB` release payload: `18,002,944 B` `aether-browser.exe` + `165,968 B` `WebView2Loader.dll`, `~357 ms` median window visibility in multi-tab restore, `~438 MB` idle total Working Set across `8` processes, `~62.9 MB` host Working Set, and `27` split React contexts).

Milestone **v2.7** converts that underlying runtime efficiency into **immediate user-perceived speed, 120Hz compositor fluidity, and deterministic Win32 UI quality**:
1. **Token-by-Token AI Assistant Streaming (`FR-1`):** Eliminates the multi-second "blind spinner" wait during Ollama, OpenAI, and Anthropic responses by streaming incremental tokens from Rust (`translator.rs` / `ipc_media_ai.rs`) to `AiAssistantPanel.tsx` with stateful `<think>` filtering and immediate `Arc<AtomicBool>` cancellation.
2. **Aura Glass 120Hz Visual Refinement & Downloads/Omnibox UX Polish (`FR-2`):** Eliminates layout-thrashing CSS width/max-width transitions in `Omnibox.tsx`, `DownloadsPopover.tsx`, and `DownloadsPage.tsx`, enforces a strict **zero `transition-all`** invariant, sharpens surface contrast/hierarchy across all 8 themes + Private Mode, preserves strict `backdrop-filter: none` parity under Eco/High-Contrast/Reduced-Motion, and streamlines download quick actions.
3. **Automated Real-Window Windows UI E2E & Regression Gate (`FR-3`):** Introduces `scripts/ui-e2e-gate.ps1` to launch the real `aether-browser.exe` binary inside an isolated temporary profile (`--data-dir` / `AETHER_DATA_DIR`), validating cold window visibility, frameless titlebar double-click maximize/restore (`IsZoomed`), resize & sidebar bounds, idle RAM/process ceilings, and clean zero-orphan teardown into a machine-readable JSON report.

### 1.2 Problem Statement
Three concrete gaps remain in `v2.6.8` despite its fast native core:
1. **Blocking Request/Response AI UX:** `crates/aether-app/src/translator.rs::ai_chat_sync_cancellable` currently forces `"stream": false` for Ollama and OpenAI and omits `"stream": true` for Anthropic, buffering the entire `ureq::Response` body (`MAX_AI_RESPONSE_BYTES = 1 MiB`) before resolving `ai:chat` or `ai:summarize-tab`. Long local LLM or reasoning-model generations stall the UI on `<Loader2 className="animate-spin" />` for 5–45 seconds, and pressing Stop (`ai:cancel`) discards any partial tokens generated so far.
2. **Sub-120Hz Layout Transitions & Download Friction:** While `index.css` already prohibits `backdrop-filter: blur()` on floating primitives (`.aether-glass-popover`, `.aether-glass-capsule`) and enforces Eco fallbacks, several active controls still transition layout geometry properties rather than GPU-composited `transform`/`opacity`:
   - `src/renderer/src/components/Omnibox.tsx` (`L914`, `L918`) uses `transition-[max-width] duration-150` and `transition-[width] duration-150`.
   - `src/renderer/src/components/popovers/DownloadsPopover.tsx` (`L432`) and `src/renderer/src/components/pages/DownloadsPage.tsx` (`L243`) animate progress bars with `transition-[width] duration-200` (and other controls in `TunnelPopover.tsx`, `PrivacySecuritySection.tsx`, `StartupUpdaterSection.tsx`, `VaultHealthPanel.tsx` similarly animate `width`), triggering layout recalculations on every tick.
   - `DownloadsPopover` and `DownloadsPage` require extra steps for frequent post-download workflows (one-click URL copy, retry/re-download vs. inline confirmation polish, quick SHA-256 verification status).
3. **No Automated Real-Window Win32 UI Gate:** Existing verification covers Vitest (`300` tests across `32` files), `cargo test --workspace` (`419` tests), and ad-hoc benchmark scripts, but lacks a repeatable, profile-safe Windows UI E2E gate that exercises the compiled Win32 `HWND` (`window_subclass.rs` `WM_NCHITTEST` / `IsZoomed` / `useWindowDragHandle.ts` / `Sidebar.tsx` bounds) against hard regression ceilings.

### 1.3 Measurable Goals

| Goal ID | Dimension | `v2.6.8` Baseline | `v2.7` Target | Verification Method |
| :--- | :--- | :--- | :--- | :--- |
| **G-1** | **AI Time-to-First-Token (TTFT) Overhead** | Full-response buffering (`100%` generation wait; 5–45 s before first visible character) | **< 25 ms** Rust-to-React IPC dispatch overhead after first upstream NDJSON/SSE token arrives; **60/120 Hz** coalesced UI flush (`<= 16.6 ms` / `<= 8.3 ms` batching) | Rust unit tests (`translator.rs` / `ipc_media_ai.rs`) + Vitest streaming reducer + `previewFallback` E2E |
| **G-2** | **120Hz Compositor Discipline** | Layout-triggering `transition-[width]` / `transition-[max-width]` in `Omnibox.tsx` & Download progress bars | **0** instances of `transition-all` and **0** layout-property transitions (`width`, `max-width`, `height`, `top`, `left`) on hot chrome paths; **100%** Eco/High-Contrast `backdrop-filter: none` parity | Static CSS/TSX lint check + Playwright/Vitest DOM style assertions + frame-time profiling |
| **G-3** | **Real-Window Win32 UI E2E Gate** | Manual window checks only | **100%** automated pass in `scripts/ui-e2e-gate.ps1` with **0** mutations to `%APPDATA%\AetherBrowser` or `Program Files` and **0** leftover OS processes | CI/local execution of `scripts/ui-e2e-gate.ps1` emitting structured JSON pass/fail report |
| **G-4** | **Idle Footprint Non-Regression** | Idle (`aether://newtab`): `8` procs, `437.68 MB` total WS (`62.88 MB` host WS), `286.48 MB` Priv | **<= 10** procs, **<= 475 MB** total WS, **<= 75 MB** host WS, **< 1,500 ms** cold window visibility | Enforced directly as hard pass/fail assertions inside `scripts/ui-e2e-gate.ps1` |

---

## 2. Functional Requirements

### FR-1: Token-by-Token AI Assistant Streaming

#### FR-1.1 Streaming Channel & Lifecycle (`ai:chat-stream`)
- Add `IPC_INVOKE.AI_CHAT_STREAM` (`'ai:chat-stream'`) alongside existing `IPC_INVOKE.AI_CHAT` (`'ai:chat'`), `IPC_INVOKE.AI_SUMMARIZE_TAB` (`'ai:summarize-tab'`), and `IPC_INVOKE.AI_CANCEL` (`'ai:cancel'`) in `src/shared/ipc.ts` and `crates/aether-app/src/browser/ipc_router.rs` / `ipc_media_ai.rs`.
- `ai:chat-stream` accepts `messages`, `options` (`tabId`, `includePageContext`, `draftConfig`, `requestId`, optional `summarizeLang`), and returns an initial acknowledgment `{ ok: true, requestId, streaming: true }` (or immediate validation/privacy error `{ ok: false, error }`) as soon as preflight validation passes—or immediately after `AiPageContextReady` DOM extraction completes—so the caller does not block on the full LLM HTTP body.
- When `includePageContext` is `true` (or `summarizeLang` is supplied), `ipc_media_ai.rs` MUST reuse the exact `v2.6.8` `check_ai_page_context_allowed` privacy gate (blocking private tabs and `shield.forgetful_domains` from egressing page text to external cloud endpoints while permitting loopback Ollama) and `resolve_effective_ai_config` origin-bound key protection (stripping saved `aiApiKey` when `draftConfig.endpoint` switches origin).
- `ai:summarize-tab` may also opt into streaming via `options.stream = true` or a shared streaming path in `AiAssistantPanel.tsx` (`handleSummarize` calling `api.ai.chatStream` with `summarizeLang`, preserving `kind: 'summarize'`, `summarizeTabId`, and `summarizeLang` metadata on the bubble). Existing `api.ai.chat` (`ai:chat`) and `api.ai.summarizeTab` (`ai:summarize-tab`) remain backwards-compatible for non-streaming callers and existing unit tests.

#### FR-1.2 Rust Multi-Provider Stream Parsers (`crates/aether-app/src/translator.rs`)
Implement a dedicated streaming entry point (`ai_chat_stream_cancellable`) in `translator.rs` using existing `active_ai_agent(is_loopback)` (`ureq::Agent` with `SsrfSafePublicResolver` for remote HTTPS and `Ipv4FirstResolver` for loopback):
1. **Ollama (`/api/chat` NDJSON):**
   - Send `"stream": true` and `"think": false` (preserving the HTTP `400` retry fallback without `"think"` if an older Ollama server rejects the unknown field, matching `translator.rs` `L1164-L1192`).
   - Read newline-delimited JSON (`BufReader::read_line` bounded by `MAX_AI_STREAM_LINE_BYTES = 64 KiB` and cumulative `MAX_AI_STREAM_BYTES = 2 MiB`).
   - Extract incremental text from `message.content` (or fallback `response`). Ignore empty keepalive lines. Terminate cleanly when `"done": true`.
2. **OpenAI & OpenAI-Compatible (`/v1/chat/completions` SSE):**
   - Send `"stream": true` in the JSON request body.
   - Parse `text/event-stream` lines starting with `data:`:
     - On `data: [DONE]`, finalize the stream cleanly.
     - Parse JSON payload and extract `choices[0].delta.content` (string) or `choices[0].delta.content[]` text parts (`type == "text"`). Ignore `choices[0].delta.reasoning_content` / `reasoning` unless no visible `content` arrives by stream completion (mirroring `extract_ai_reply_text` fallback semantics).
     - Handle mid-stream JSON `{ "error": { "message": ... } }` frames as fatal stream errors.
3. **Anthropic (`/v1/messages` SSE):**
   - Send `"stream": true` alongside `x-api-key` and `anthropic-version: 2023-06-01`.
   - Parse SSE `event:` / `data:` pairs:
     - `content_block_delta`: emit `delta.text` ONLY when `delta.type == "text_delta"` (skip `thinking_delta` and `input_json_delta`).
     - `message_stop`: finalize stream cleanly.
     - `error`: extract `error.message` and emit fatal stream error.
4. **Error & Timeout Parity:**
   - Preserve `format_ureq_error` / `format_http_status_error` sanitization and 4 KiB error body cap (`MAX_AI_ERROR_BODY_BYTES`).
   - Check `cancel_flag.load(Ordering::Acquire)` before connect and before/after every line read.

#### FR-1.3 Streaming `<think>` Tag & Reasoning Mode Stripping
- Introduce a stateful streaming sanitizer (`StreamingThinkFilter`) in `translator.rs` so reasoning blocks emitted inline by local/reasoning models (e.g., Qwen3, DeepSeek-R1) never flash raw `<think>...</think>` tokens in the user bubble:
  - Case-insensitive detection of `<think>` and `</think>` across arbitrary token chunk boundaries (e.g. `"<thi"` + `"nk>"` buffered in a small lookahead tail until matched or disproven).
  - Text inside `<think>...</think>` is suppressed from visible `delta` chunks; once `</think>` is matched, subsequent text flows immediately with leading whitespace trimmed only at the transition boundary.
  - **Reasoning-only fallback:** Track buffered thinking text (capped at `64 KiB`); if the stream finishes (`done`) with **zero** non-whitespace visible output outside `<think>` tags, emit the captured thinking text in `event:ai-stream-done` (mirroring `strip_think_tags` in `translator.rs` `L960-L985`), or return `"AI returned an empty response"` if both are empty.

#### FR-1.4 Integrated Cancellation (`ai:cancel` + `Arc<AtomicBool>`)
- Register every `ai:chat-stream` job in `BrowserEngine.active_ai_requests: HashMap<String, (String, Arc<AtomicBool>)>` keyed by `request_id` (and in `pending_ai_jobs` during page context extraction), reusing `cancel_active_ai_requests` in `ipc_media_ai.rs`.
- When `ai:cancel(requestId?)` is invoked:
  - Set `cancel_flag.store(true, Ordering::Release)` immediately.
  - The background reader thread aborts on the next line/chunk boundary (or immediately if queued), skips emitting further chunks, and emits exactly one terminal `event:ai-stream-done` with `{ requestId, ok: false, cancelled: true, fullText, error: "Request cancelled" }` so the frontend retains partial streamed text cleanly without error-toast noise.
- Note on `ureq` socket blocking: if a remote server stalls mid-stream without sending bytes, the socket read timeout (`ai_local_agent` 115 s / `ai_agent` 60 s) bounds worst-case thread lifetime, while `requestSeqBySessionRef` + `cancelled` ignore ensures the UI transitions to idle in **< 5 ms** on user Stop click.

#### FR-1.5 Incremental React Bubble Rendering, Coalescing & `previewFallback`
- **Rust-Side Coalescing:** To prevent flooding WebView2 `PostWebMessageAsJson` when local Ollama emits >150 tokens/s, the Rust stream worker batches tokens over a `16 ms` window (or `>= 32` UTF-8 bytes, whichever occurs first, flushing immediately on stream completion) before sending `UserEvent::EmitEvent` -> `event:ai-stream-chunk`.
- **Frontend (`AiAssistantPanel.tsx`):**
  - Subscribe to `api.on.aiStreamChunk` and `api.on.aiStreamDone` inside `AiAssistantPanel` using `requestId` correlation (`activeRequestIdBySessionRef`) and session-isolated state (`normalMessages` vs. `privateChats[privateSessionKey]` — preserving full Private tab/workspace memory isolation).
  - Append an assistant placeholder message marked `isStreaming: true` as soon as the stream starts, updating only that tail message on each `ai-stream-chunk` (appending `delta` or syncing `fullText`).
  - Throttle `bottomRef.current?.scrollIntoView` to `requestAnimationFrame` while streaming so scrolling stays locked to monitor refresh without layout thrash; pause auto-scroll if the user manually scrolls upward inside the message list.
  - Render streaming content incrementally via `SafeMarkdownPreview` (keeping existing XSS-safe link validation via `isSafeNavigationUrl`). Hide action buttons (`Copy`, `Regenerate`) while `isStreaming` is `true`, and show an inline subtle cursor/stop control; on `ai-stream-done` (`cancelled: true`), preserve partial `content` if non-empty and display the non-intrusive `stoppedNotice`.
  - **Timeout Budget:** Update `getChannelTimeoutMs` in `src/renderer/src/services/nativeTransport.ts` (`L81-L99`) so `IPC_INVOKE.AI_CHAT_STREAM` uses the standard acknowledgement timeout (or 120 s when `includePageContext` DOM extraction is active), because actual token streaming completes asynchronously over `IPC_EVENTS` rather than holding the RPC promise open.
- **`previewFallback.ts`:**
  - Implement `ai.chatStream` and `on.aiStreamChunk` / `on.aiStreamDone` in `src/renderer/src/services/previewFallback.ts` emitting realistic multi-chunk word-by-word simulated tokens (`~25 ms` interval) that respect `ai.cancel(requestId)` — enabling deterministic Vitest and `pnpm dev` verification without native Rust.

---

### FR-2: Aura Glass 120Hz Visual Refinement & Downloads/Omnibox UX Polish

#### FR-2.1 Zero `transition-all` & 120Hz GPU-Composited Transitions
- **Hard Invariant:** **Zero** occurrences of Tailwind `transition-all` or CSS `transition: all` anywhere in `src/renderer/src/`.
- **Eliminate Layout-Property Transitions:** Refactor all existing layout-triggering transitions identified in `v2.6.8` to compositor-only (`transform`, `opacity`) or paint-cheap color transitions (`background-color`, `border-color`, `color`):
  1. `src/renderer/src/components/Omnibox.tsx` (`L914`, `L918`): Remove `transition-[max-width] duration-150` and `transition-[width] duration-150` on the inline/compact omnibox wrappers; achieve focus emphasis via GPU-friendly `opacity` / `transform` / `box-shadow` (`transition-[background-color,border-color,box-shadow] duration-150`) and instant/static flex sizing so focusing the omnibox never reflows adjacent caption-bar pills at 120Hz.
  2. **Progress Bars (`DownloadsPopover.tsx` `L432`, `DownloadsPage.tsx` `L243`, `TunnelPopover.tsx` `L538`, `PrivacySecuritySection.tsx` `L632`, `StartupUpdaterSection.tsx` `L706`, `VaultHealthPanel.tsx` `L137`):** Replace `transition-[width]` + dynamic `style={{ width: '${percent}%' }}` with `w-full origin-left transition-transform duration-150 ease-out` + `style={{ transform: 'scaleX(${percent / 100})' }}` (matching the pattern already proven in `ReaderOverlay.tsx` `L946`).
  3. **Micro-Transitions (`index.css`):** Define standardized Aura motion tokens (`--aether-ease-snappy: cubic-bezier(0.2, 0.8, 0.2, 1)`, `--aether-dur-micro: 110ms`, `--aether-dur-state: 140ms`) and ensure `.aether-pop-in` remains opacity-only (`L1261-L1272`) so `OverlayCutoutSync` Win32 `SetWindowRgn` cutouts never desynchronize from popover bounds.

#### FR-2.2 Surface Hierarchy, Eco & High-Contrast Parity
- **Crisp Surface Layering:** Audit `index.css` surface elevation tokens (`--aether-bg` -> `--aether-surface` -> `--aether-elevated` -> `--aether-hover`) across all 8 themes (`light`, `paper`, `dark`, `midnight`, `nord`, `rose-pine`, `forest`, plus `html.aether-private-mode`) to ensure consistent `1px` specular top highlight (`--aether-specular` / `--aether-glass-specular`) and readable muted text contrast (`>= 4.5:1` standard, `>= 7:1` AAA in `.high-contrast`).
- **Eco / High-Contrast / Reduced-Motion Parity:**
  - Floating primitives (`.aether-glass-popover`, `.aether-glass-capsule`) and `.aether-ntp-surface` remain zero-blur (`backdrop-filter: none`) across all modes so Win32 cutouts and 60 FPS video never pay offscreen blur pass costs.
  - `.eco-reduced-motion`, `html.aether-eco`, `.high-contrast`, and `@media (prefers-reduced-motion: reduce)` MUST unconditionally enforce `-webkit-backdrop-filter: none !important; backdrop-filter: none !important;`, disable `.download-pulse` / `.aether-loading-bar` / `.animate-spin` / `.animate-pulse`, and collapse transitions to `0.001ms` (`index.css` `L1211-L1315`).
  - Any new v2.7 streaming cursor or download state indicator MUST explicitly respect `.eco-reduced-motion` and `prefers-reduced-motion: reduce` (rendering static indicator instead of blinking/pulsing).

#### FR-2.3 Omnibox & Downloads Quick-Action UX Polish
- **Omnibox UX Polish (`Omnibox.tsx`, `OmniboxSuggestions.tsx`):**
  - Stabilize focus/selection state so clicking the Omnibox URL slot immediately selects the full URL cleanly without horizontal scroll jump, and preserve keyboard navigation (`ArrowUp`/`ArrowDown`/`Tab`/`Escape`) without triggering layout reflow in `AuraCaptionBar` (`h-[32px]`) or `UnifiedIslandBar`.
  - Keep active Container badge + Security icon + Page Action pills aligned on a strict `4px` spacing grid with zero text truncation jitter when toggling edit vs. display mode.
- **Downloads Quick Actions (`DownloadsPopover.tsx`, `DownloadsPage.tsx`):**
  - **One-Click Copy Source URL:** Add a quick `Copy URL` button (with transient check feedback) on each download item in `DownloadsPage` (and inside `DownloadsPopover` item actions or overflow/hover row) using `navigator.clipboard.writeText` (guarded for non-empty `http(s):` URLs).
  - **Inline Active Speed + ETA in Popover:** Surface compact ETA alongside `formatSpeed(dl.speedBytesPerSec)` when `hasKnownTotal && dl.speedBytesPerSec > 0` in `DownloadsPopover.tsx` (sharing `formatEtaSeconds` extracted from `DownloadsPage.tsx` into `src/renderer/src/utils/downloads.ts` to eliminate logic duplication).
  - **Open / Show-in-Folder / Retry Polish:** Keep dangerous executable confirmation (`dl.isDangerous` -> `confirmOpenId` / `confirmDangerousItem`) and `api.downloads.open(id, true)` strictly intact; add quick keyboard-accessible focus styles (`focus-visible`) and `scaleX` progress bars; in `DownloadsPopover`, add a compact "Open Downloads Folder" or quick "Clear Completed" single-line confirmation polish without increasing popover height beyond viewport bounds.

---

### FR-3: Automated Real-Window Windows UI E2E & Regression Gate (`scripts/ui-e2e-gate.ps1`)

#### FR-3.1 Strict Profile & Installation Isolation
- **Safety Invariant:** `scripts/ui-e2e-gate.ps1` MUST NEVER read, modify, lock, or delete `%APPDATA%\AetherBrowser`, `%LOCALAPPDATA%\AetherBrowser`, or `C:\Program Files\AetherBrowser`.
- Every test run MUST create a fresh, unique temporary profile directory under `$env:TEMP\aether-ui-e2e-<timestamp>-<pid>` and pass it via BOTH `--data-dir "$TempProfileDir"` and `$env:AETHER_DATA_DIR = $TempProfileDir` (leveraging the existing CLI & env resolution in `crates/aether-app/src/installer.rs::handle_cli_action_if_needed`, `L1198-L1208`).
- Pre-seed or verify `settings.json` inside `$TempProfileDir` as needed per test case (e.g., testing default `dark` + `eco` vs. `spatial` / `island` chrome styles) without altering host user settings.
- Target binary resolution order: explicit `-ExePath` parameter -> `target\release\aether-browser.exe` (default gate target) -> fail-fast if missing (with optional `-Build` switch).

#### FR-3.2 Win32 Real-Window Verification Scenarios
Using PowerShell 5.1 (`powershell.exe`, `;`-separated statements with explicit `$LASTEXITCODE` / error checks — **never** `&&` or `||`) + Win32 P/Invoke (`user32.dll`, `dwmapi.dll`, `kernel32.dll`) and UI Automation (`UIAutomationClient` / `System.Windows.Automation`) where applicable:
1. **Cold Launch & Window Visibility Latency:**
   - Start `aether-browser.exe --data-dir "$TempProfileDir" aether://newtab` with `Stopwatch`.
   - Poll for the process's top-level visible `HWND` (`IsWindowVisible(hwnd) == true`, `GetWindowRect` width > 0 and height > 0, window title containing `"Aether Browser"` or `"New Tab"`).
   - Assert cold visibility latency **<= 1,500 ms** (target `< 500 ms` warm / `<= 1,500 ms` cold CI margin).
2. **Top-Bar Empty-Space Double-Click Maximize & Restore (`IsZoomed`):**
   - Bring the Aether `HWND` to foreground, read `GetWindowRect` and `IsZoomed(hwnd)` (must initially be `false`).
   - Compute a safe empty-space coordinate in the top caption/tab bar (e.g., top-center / open titlebar drag zone avoiding window control buttons `maxButtonRect` and omnibox controls, verified via UIA bounding boxes or safe offset within top `32 px` caption bar).
   - Synthesize a double-click (`SendInput` / mouse left down-up-down-up within `GetDoubleClickTime()`).
   - Wait up to `1,000 ms` and assert `IsZoomed(hwnd) == true` and client width/height match monitor `rcWork` (`SystemInformation.WorkingArea`).
   - Synthesize a second double-click at the same empty-space top-bar coordinate and assert `IsZoomed(hwnd) == false` and window bounds restore to pre-maximize dimensions (`+- 4 px` DPI tolerance).
3. **Frameless Resize & Sidebar Bounds Integrity:**
   - Synthesize a Win32 border resize drag on the right or bottom-right edge (`WM_NCHITTEST` `HTRIGHT` / `HTBOTTOMRIGHT` region in `window_subclass.rs::hit_test_frameless`, `L305-L325`), asserting `GetWindowRect` grows/shrinks smoothly within work area without collapsing below minimum dimensions (`width >= 640`, `height >= 480`).
   - Toggle/open the right Sidebar panel (e.g. `Ctrl+Shift+B` / `Alt+A` AI panel or Sidebar button via UIA) and verify sidebar panel width remains clamped to `[280 px, 560 px]` (`MIN_SIDEBAR_WIDTH = 280`, `MAX_SIDEBAR_WIDTH = 560` in `Sidebar.tsx` `L63-L64`, capped at `85vw`) and does not clip or occlude the active `WebView2` client area incorrectly.
4. **Idle RAM & Process-Count Ceilings:**
   - After settling (`5–10 s` on `aether://newtab`), enumerate ONLY the launched `aether-browser.exe` PID and its descendant/child `msedgewebview2.exe` processes via `Get-CimInstance Win32_Process` (parent-PID tree walk — never counting unrelated user browsers/WebView2 apps).
   - Assert:
     - Scoped process count **<= 10** (v2.6.8 baseline is `8`).
     - Host `aether-browser.exe` Working Set **<= 75 MB** (v2.6.8 baseline is `62.88 MB`).
     - Total tree Working Set **<= 475 MB** (v2.6.8 baseline is `437.68 MB`).
     - Total tree Private Bytes **<= 325 MB** (v2.6.8 baseline is `286.48 MB`).
5. **Clean Teardown & JSON Report:**
   - Send graceful close (`WM_CLOSE` / `CloseMainWindow()`), wait up to `5,000 ms` for clean exit (`WaitForExit`), assert exit code `0` and verify `session.active` & `profile.lock` are removed inside `$TempProfileDir` (proving `StorageManager::flush()` completed cleanly).
   - On failure or timeout, force-kill only PIDs belonging to the test's spawned process tree, clean up `$TempProfileDir` (unless `-KeepTempProfile` is set for diagnostics), and verify **0** leftover test processes remain.
   - Emit a deterministic JSON report to `artifacts/ui-e2e-report.json` (or `-ReportPath` parameter) containing timestamp, binary path & SHA-256, measured latencies, `IsZoomed` before/after states, resize/sidebar bounds, scoped process/RAM metrics, pass/fail per check, and overall gate exit status (`0` pass, `1` fail).

---

## 3. Exact TypeScript / Rust IPC Contracts & Event Payloads

### 3.1 TypeScript Contracts (`src/shared/types.ts` & `src/shared/ipc.ts`)

#### Additions to `src/shared/types.ts`
```ts
export interface AiChatMessage {
  role: 'system' | 'user' | 'assistant';
  content: string;
  timestamp?: number;
}

export interface AiStreamStartResponse {
  ok: boolean;
  requestId: string;
  streaming: boolean;
  provider?: string;
  model?: string;
  error?: string;
}

export interface AiStreamChunkPayload {
  requestId: string;
  delta: string;
  fullText: string;
  seq: number;
  provider?: string;
  model?: string;
}

export interface AiStreamDonePayload {
  requestId: string;
  ok: boolean;
  fullText: string;
  cancelled?: boolean;
  provider?: string;
  model?: string;
  error?: string;
}
```

#### Additions to `src/shared/ipc.ts`
```ts
// Inside IPC_INVOKE:
AI_CHAT_STREAM: 'ai:chat-stream',

// Inside IPC_EVENTS:
AI_STREAM_CHUNK: 'event:ai-stream-chunk',
AI_STREAM_DONE: 'event:ai-stream-done',

// Inside AetherAPI['ai']:
chatStream(
  messages: AiChatMessage[],
  options?: {
    tabId?: string;
    includePageContext?: boolean;
    summarizeLang?: string;
    draftConfig?: AiDraftConfig;
    requestId?: string;
  },
  draftConfig?: AiDraftConfig
): Promise<AiStreamStartResponse>;

// Inside AetherAPI['on']:
aiStreamChunk(cb: (payload: AiStreamChunkPayload) => void): () => void;
aiStreamDone(cb: (payload: AiStreamDonePayload) => void): () => void;
```

### 3.2 Rust Contracts (`crates/aether-app/src/`)

#### `events.rs` (`UserEvent` additions)
- `UserEvent::AiPageContextReady` extends with `stream: bool` (default `false` for legacy `ai:chat` / `ai:summarize-tab`, `true` for `ai:chat-stream`).
- Streaming background threads reuse existing `UserEvent::EmitEvent { window_id, channel, payload }` (and/or `UserEvent::AiStreamFinished { request_id }` for cleanup if desired; `active_ai_requests.retain(|_, (_, f)| Arc::strong_count(f) > 1)` already prunes finished jobs automatically on insert/cancel).

#### `browser/ipc_media_ai.rs` Dispatch & Payloads
- **Invoke `ai:chat-stream`:**
  - Request args:
    ```json
    {
      "messages": [{ "role": "user", "content": "..." }],
      "tabId": "tab-1",
      "includePageContext": true,
      "summarizeLang": "en",
      "requestId": "ai-1734000000000-1",
      "draftConfig": { "provider": "ollama", "endpoint": "http://127.0.0.1:11434", "model": "llama3.2" }
    }
    ```
  - Immediate/Deferred RPC reply (`__aetherResolve`):
    - Accepted: `{ "ok": true, "requestId": "ai-...", "streaming": true, "provider": "ollama", "model": "llama3.2" }`
    - Rejected preflight (empty messages, private/forgetful external block, missing API key, invalid endpoint): `{ "ok": false, "requestId": "ai-...", "streaming": false, "error": "..." }`
- **Event `event:ai-stream-chunk` (`__aetherEmit`):**
  ```json
  {
    "requestId": "ai-1734000000000-1",
    "delta": "Hello",
    "fullText": "Hello",
    "seq": 1,
    "provider": "ollama",
    "model": "llama3.2"
  }
  ```
- **Event `event:ai-stream-done` (`__aetherEmit`):**
  ```json
  {
    "requestId": "ai-1734000000000-1",
    "ok": true,
    "fullText": "Hello world!",
    "cancelled": false,
    "provider": "ollama",
    "model": "llama3.2"
  }
  ```
  (On cancellation: `ok: false, cancelled: true, fullText: "<partial>", error: "Request cancelled"`.)
- **Invoke `ai:cancel`:**
  - Request args: `{ "requestId": "ai-..." }` (or omitted to cancel all active AI requests).
  - Behavior: Atomically stores `true` into the matched `Arc<AtomicBool>` (`Ordering::Release`) for both buffered (`ai:chat`, `ai:summarize-tab`) and streaming (`ai:chat-stream`) jobs, returning `true` if at least one active or pending request was cancelled.

#### `translator.rs` Streaming API
```rust
pub enum AiStreamEvent<'a> {
    Delta { delta: &'a str, full_text: &'a str },
}

pub fn ai_chat_stream_cancellable<F>(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String>
where
    F: FnMut(&str, &str);
```

---

## 4. Non-Functional Budgets & Telemetry Targets

| Category | Metric | Budget / Target | Enforcement Mechanism |
| :--- | :--- | :--- | :--- |
| **Streaming Latency** | Rust chunk -> React state dispatch | **<= 25 ms** per coalesced batch (`16 ms` or `>= 32 B` coalescing window) | `translator.rs` stream loop + `UserEvent::EmitEvent` |
| **Streaming Memory** | Max buffered AI stream response | **<= 2 MiB** (`MAX_AI_STREAM_BYTES`), max single SSE/NDJSON line **<= 64 KiB** | Bounded `BufRead` line reader in `translator.rs` |
| **Frame Rate / GPU** | Chrome UI transition budget | **120 Hz** (`<= 8.33 ms` frame budget); **0% idle GPU** | Zero `transition-all`, zero `width`/`max-width` transitions, zero `backdrop-filter: blur()` on popovers/capsules, Eco/HC `backdrop-filter: none` |
| **Cold Window Paint** | Launch to visible Win32 `HWND` | **<= 1,500 ms** cold gate (`< 500 ms` typical warm/restored) | `compositor.rs::flush_initial_window_paint`, `scripts/ui-e2e-gate.ps1` |
| **Process Ceiling** | Idle `aether-browser.exe` + child WebView2 tree | **<= 10** processes (`v2.6.8` baseline: `8`) | `scripts/ui-e2e-gate.ps1` parent-PID tree check |
| **RAM Ceiling (Idle)** | Host Working Set / Total Tree WS / Private | Host **<= 75 MB** · Total WS **<= 475 MB** · Private **<= 325 MB** | `scripts/ui-e2e-gate.ps1` `Win32_Process` telemetry check |
| **Security & Privacy** | Private/Forgetful page context & SSRF | **0** external cloud leaks; **0** SSRF bypasses; **0** user profile touches in E2E | `check_ai_page_context_allowed`, `SsrfSafePublicResolver`, `--data-dir "$TempProfileDir"` |
| **Binary Size** | Release `aether-browser.exe` + `WebView2Loader.dll` | **<= 18.0 MiB** combined (`v2.6.8` baseline: `17.33 MiB` / `18,168,912 B`) | `cargo build --release` size check (no new heavy crates) |

---

## 5. Mermaid Sequence Diagram: Token-by-Token AI Streaming & Cancellation

```mermaid
sequenceDiagram
    autonumber
    participant UI as "AiAssistantPanel (React)"
    participant Transport as "nativeTransport.ts (IPC)"
    participant Engine as "ipc_media_ai.rs (BrowserEngine)"
    participant Stream as "translator.rs (Stream Worker)"
    participant Provider as "Ollama / OpenAI / Anthropic"

    UI->>+Transport: "ai.chatStream(messages, { tabId, includePageContext, requestId })"
    Transport->>+Engine: "window.ipc.postMessage ai:chat-stream"

    alt includePageContext is true
        Engine->>Engine: "check_ai_page_context_allowed (Private & Forgetful guard)"
        Engine->>Engine: "extract_translatable_nodes_async -> AiPageContextReady"
    end

    Engine->>Engine: "Register (ipc_id, Arc<AtomicBool>) in active_ai_requests"
    Engine->>Stream: "std::thread::spawn ai_chat_stream_cancellable"
    Engine-->>-Transport: "__aetherResolve { ok: true, requestId, streaming: true }"
    Transport-->>-UI: "Resolve start ACK -> mount streaming assistant bubble"

    Stream->>+Provider: "POST /api/chat or /v1/chat/completions or /v1/messages (stream=true)"
    loop Until done, error, or cancel_flag == true
        Provider-->>Stream: "NDJSON line or SSE data: token chunk"
        Stream->>Stream: "StreamingThinkFilter strips <think>...</think> across boundaries"
        Stream->>Engine: "Coalesced (>=16ms or >=32B) UserEvent::EmitEvent"
        Engine-->>UI: "__aetherEmit event:ai-stream-chunk { requestId, delta, fullText, seq }"
        UI->>UI: "Update tail bubble + rAF-throttled scrollIntoView"

        opt User clicks Stop button
            UI->>Transport: "ai.cancel(requestId)"
            Transport->>Engine: "ai:cancel -> cancel_active_ai_requests"
            Engine->>Stream: "cancel_flag.store(true, Release)"
            Stream-->>Engine: "Abort read loop & send terminal cancelled result"
            Engine-->>UI: "__aetherEmit event:ai-stream-done { requestId, ok: false, cancelled: true, fullText }"
        end
    end
    Provider-->>-Stream: "Stream EOF / [DONE] / message_stop"
    Stream-->>Engine: "Final sanitized fullText"
    Engine-->>UI: "__aetherEmit event:ai-stream-done { requestId, ok: true, fullText }"
    UI->>UI: "Finalize bubble (isStreaming=false, show Copy & Regenerate)"
```

---

## 6. Acceptance Criteria Checklist & Test Verification Matrix

### 6.1 Acceptance Criteria Checklist

#### FR-1: AI Streaming
- [ ] `IPC_INVOKE.AI_CHAT_STREAM`, `IPC_EVENTS.AI_STREAM_CHUNK`, and `IPC_EVENTS.AI_STREAM_DONE` are defined in `src/shared/ipc.ts` with matching types in `src/shared/types.ts`, `nativeTransport.ts`, and `previewFallback.ts`.
- [ ] Ollama NDJSON (`/api/chat`), OpenAI SSE (`/v1/chat/completions`), and Anthropic SSE (`/v1/messages`) stream incremental tokens end-to-end without waiting for generation completion.
- [ ] `StreamingThinkFilter` strips `<think>...</think>` blocks even when tags span chunk boundaries and preserves reasoning-only fallback if visible content is empty.
- [ ] Private tabs and `shield.forgetful_domains` cannot stream page context to external cloud providers; `draftConfig` origin change strips saved `aiApiKey`.
- [ ] Clicking **Stop** invokes `ai:cancel(requestId)`, sets `Arc<AtomicBool>`, halts subsequent chunks, preserves partial text in the UI bubble, and leaves `AiAssistantPanel` responsive for a new prompt.
- [ ] Switching between Normal and Private sessions during an active stream keeps stream updates strictly scoped to the originating `sessionKey` (`normal` vs. `private:*`).

#### FR-2: 120Hz Aura Glass & Downloads/Omnibox Polish
- [ ] `rg "transition-all"` / `Select-String "transition-all"` across `src/renderer/src/` returns **0** matches.
- [ ] `Omnibox.tsx` (`L914`, `L918`) and all progress bars (`DownloadsPopover.tsx`, `DownloadsPage.tsx`, `TunnelPopover.tsx`, `PrivacySecuritySection.tsx`, `StartupUpdaterSection.tsx`, `VaultHealthPanel.tsx`) use GPU-composited `transform: scaleX(...)` / non-layout transitions instead of `transition-[width]` / `transition-[max-width]`.
- [ ] `.eco-reduced-motion`, `html.aether-eco`, `.high-contrast`, and `prefers-reduced-motion: reduce` enforce `backdrop-filter: none !important` and disable decorative animations (including any streaming cursor indicator).
- [ ] `DownloadsPopover.tsx` and `DownloadsPage.tsx` share `formatEtaSeconds` from `src/renderer/src/utils/downloads.ts`, support quick Copy URL / Open / Show-in-Folder / Retry actions, and preserve `isDangerous` confirmation guards.

#### FR-3: Real-Window Windows UI E2E Gate (`scripts/ui-e2e-gate.ps1`)
- [ ] `scripts/ui-e2e-gate.ps1` uses PowerShell 5.1-compatible syntax (`;`, `$LASTEXITCODE`, zero `&&`/`||`) and runs exclusively against an isolated `--data-dir` / `AETHER_DATA_DIR` temp profile.
- [ ] Host `%APPDATA%\AetherBrowser`, `%LOCALAPPDATA%\AetherBrowser`, and `Program Files` are untouched before, during, and after the gate run.
- [ ] Gate verifies: cold window visibility (`<= 1,500 ms`), empty-space top-bar double-click maximize (`IsZoomed == true`) & restore (`IsZoomed == false`), border resize & sidebar bounds (`[280, 560]` px), scoped idle RAM/process ceilings (`<= 10` procs, `<= 75 MB` host WS, `<= 475 MB` total WS), clean exit (`session.active` & `profile.lock` removed), and zero leftover processes.
- [ ] Gate outputs a structured JSON report and returns non-zero exit code on any failed assertion.

### 6.2 Test Verification Matrix

| Layer | Suite / Command | What It Verifies |
| :--- | :--- | :--- |
| **Rust Unit Tests** | `cargo test --workspace` | `translator.rs`: Ollama NDJSON parser, OpenAI/Anthropic SSE `data:` & `error` parsers, `StreamingThinkFilter` split-tag & reasoning-only fallback, `Arc<AtomicBool>` mid-stream cancellation, `MAX_AI_STREAM_BYTES` bound; `ipc_media_ai.rs`: `ai:chat-stream` preflight privacy/key-strip & `ai:cancel` integration |
| **Rust Lint & Format** | `cargo fmt --check` ; `cargo clippy --workspace --all-targets -- -D warnings` | Zero warnings across all crates (`aether-core`, `aether-shield`, `aether-tunnel`, `aether-vault`, `aether-app`) |
| **TypeScript & Build** | `pnpm typecheck` ; `pnpm build:renderer` | Strict TS contract parity (`ipc.ts`, `types.ts`, `nativeTransport.ts`, `AiAssistantPanel.tsx`, `DownloadsPopover.tsx`, `DownloadsPage.tsx`) and clean Vite production bundle (`previewFallback` tree-shaken) |
| **Frontend Unit Tests** | `pnpm test` (Vitest) | `AiAssistantPanel` streaming chunk accumulation, Stop/Cancel partial text preservation, Private session isolation, `previewFallback.ai.chatStream`, `downloads.ts` `formatEtaSeconds` & progress math, CSS zero-`transition-all` static guard |
| **Real-Window Win32 E2E** | `powershell -ExecutionPolicy Bypass -File scripts/ui-e2e-gate.ps1` | Real `target\release\aether-browser.exe` launch in isolated temp profile: cold visibility, top-bar double-click `IsZoomed` maximize/restore, resize & sidebar bounds, idle RAM/process ceilings, clean teardown & JSON report |

---

## 7. Explicit Scope Boundary (Out of Scope / Deferred)

- **Windows Authenticode Code Signing & EV Certificate Provisioning:** Acquiring, configuring, or running `signtool.exe` / hardware-token or cloud-KMS code signing on `aether-browser.exe`, `WebView2Loader.dll`, or the Inno Setup installer is **explicitly out of scope and deferred** for Milestone v2.7. Release binaries built and tested under v2.7 remain unsigned local/CI artifacts; `strictUpdateSignature` and Authenticode pipeline integration are unchanged from `v2.6.8`.
- **Out-of-Scope Features:** New AI provider integrations (e.g., Gemini native SDK, local ONNX/WebGPU inference), multi-tab AI agentic DOM automation, and non-Windows platforms (macOS/Linux) are outside v2.7.
