import { IPC_EVENTS, IPC_INVOKE, type AetherAPI, type AiDraftConfig, type CreateTabOptions } from '@shared/ipc';
import type {
  AetherModManifest,
  AiChatMessage,
  AiChatResponse,
  AiModelsResponse,
  AiPosture,
  AiStreamChunkPayload,
  AiStreamDonePayload,
  AiStreamStartResponse,
  AppInstallStatus,
  AppUpdateState,
  Bookmark,
  BrowserSettings,
  BrowserSnapshot,
  BrowserProfile,
  ByocProvider,
  CheckpointChallenge,
  ChromeLayoutInsets,
  ClosedTabEntry,
  DetectedBrowser,
  DownloadItem,
  EcoMode,
  EcoPolicy,
  ExtensionInstallResult,
  ExtensionsManifest,
  FilterListInfo,
  FilterListsStatus,
  FindInPageResult,
  GlanceState,
  HistoryEntry,
  ImportOptions,
  ImportResult,
  MediaSessionInfo,
  MemoryFact,
  OmniboxSuggestion,
  OverlayCutoutRect,
  PilotBoostResult,
  PilotStatus,
  PilotTidyResult,
  ProfileSwitchResult,
  ProfilesManifest,
  PwaManifestSummary,
  ReaderModeContent,
  ReadingListItem,
  ResourceLimiterConfig,
  ScreenshotClip,
  ScreenshotMode,
  ScreenshotResult,
  SessionSnapshot,
  SidebarAppState,
  SiteBoostConfig,
  SpaceRouteEventPayload,
  SpaceRouteTestResult,
  SpaceRoutingRule,
  SplitLayoutPreset,
  SplitPaneSlot,
  SplitViewState,
  SyncPairingResult,
  SyncTier,
  SystemMetrics,
  Tab,
  TabFolder,
  TabGroup,
  TabGroupColor,
  TabMetricsDeltaMap,
  TabPinTier,
  ThemeMode,
  TranslateStatePayload,
  VaultPasskeySummary,
  VaultSshKeySummary,
  WindowState,
  Workspace,
  WorkspaceUpdate,
} from '@shared/types';
import type {
  BlockedRequestEvent,
  ClearBrowsingDataOptions,
  FolderPickResult,
  ForgetfulDomainToggleResult,
  InlineAutofillKind,
  InlineAutofillRequest,
  InlineAutofillResult,
  PasswordGenOptions,
  PermissionDecision,
  PermissionPromptPayload,
  PermissionPromptResponsePayload,
  PermissionType,
  SecurityAuditSummary,
  ShieldConfig,
  ShieldStats,
  SitePermissionRecord,
  SiteSecurityInfo,
  SiteShieldOverride,
  TotpCode,
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
  VaultAddress,
  VaultAddressInput,
  VaultAutofillStatePayload,
  VaultBreachReport,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultCommitPromptResult,
  VaultEntry,
  VaultEntrySummary,
  VaultHealthReport,
  VaultHelloStatus,
  VaultPasswordPromptPayload,
  VaultStatus,
  SyncConfigPatch,
  SyncOperationResult,
  SyncSetupResult,
  SyncStatus,
} from '@shared/security-types';
import { registerNativeClipboardBridge } from '../utils/clipboard';
import { hasUnsafeUrlScheme } from '../utils/format';
import { normalizeBoostConfig } from './boostUtils';

const RPC_TIMEOUT_DEFAULT_MS = 30_000;
const RPC_TIMEOUT_LONG_MS = 120_000;

export function getChannelTimeoutMs(channel: string): number {
  if (
    channel === IPC_INVOKE.DIALOG_PICK_FOLDER ||
    channel === IPC_INVOKE.SYNC_BYOC_PICK_FOLDER ||
    channel === IPC_INVOKE.EXTENSIONS_INSTALL_UNPACKED ||
    channel === IPC_INVOKE.EXTENSIONS_INSTALL_ARCHIVE ||
    channel === IPC_INVOKE.SYNC_EXPORT_BUNDLE ||
    channel === IPC_INVOKE.SYNC_IMPORT_BUNDLE
  ) {
    return 0;
  }
  if (
    (channel.startsWith('ai:') &&
      channel !== IPC_INVOKE.AI_CANCEL &&
      channel !== IPC_INVOKE.AI_CHAT_STREAM) ||
    channel === IPC_INVOKE.VAULT_CHECK_BREACHES ||
    channel === IPC_INVOKE.SHIELD_UPDATE_FILTER_LISTS ||
    channel === IPC_INVOKE.IMPORTER_RUN ||
    channel === IPC_INVOKE.TAB_TRANSLATE ||
    channel === IPC_INVOKE.TAB_TRANSLATE_IN_PLACE ||
    channel === IPC_INVOKE.TRANSLATE_TEXT ||
    channel === IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA ||
    channel === IPC_INVOKE.TUNNEL_TEST_CONNECTION ||
    channel === IPC_INVOKE.SYNC_SETUP_KEY ||
    channel === IPC_INVOKE.SYNC_RUN_NOW ||
    channel === IPC_INVOKE.SYNC_BYOC_SYNC_NOW ||
    channel === IPC_INVOKE.SYNC_JOIN_PAIRING ||
    channel === IPC_INVOKE.PILOT_TIDY_TABS ||
    channel === IPC_INVOKE.PILOT_GENERATE_BOOST
  ) {
    return RPC_TIMEOUT_LONG_MS;
  }
  return RPC_TIMEOUT_DEFAULT_MS;
}

export interface WebViewMessageListenerEvent {
  data: unknown;
}

export interface WebViewHostBridge {
  addEventListener?: (
    type: 'message',
    listener: (event: WebViewMessageListenerEvent) => void
  ) => void;
  removeEventListener?: (
    type: 'message',
    listener: (event: WebViewMessageListenerEvent) => void
  ) => void;
}

export interface WebViewPostMessageEnvelope {
  t?: 'res' | 'ev' | string;
  id?: string;
  ok?: boolean;
  p?: unknown;
  ch?: string;
}

export interface NativeIpcWindow {
  ipc?: {
    postMessage: (message: string) => void;
  };
  chrome?: {
    webview?: WebViewHostBridge;
  };
  __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
  __aetherEmit?: (channel: string, payload: unknown) => void;
}

declare global {
  interface Window extends NativeIpcWindow {
    webkitAudioContext?: typeof AudioContext;
  }
}

export const BOOSTS_STORAGE_KEY = 'aether.siteBoosts';
export const SESSIONS_STORAGE_KEY = 'aether.savedSessions';
export const READING_LIST_KEY = 'aether.readingList';
export const NOTES_KEY = 'aether.quickNotes';
export const AETHER_CHROME_STORAGE_PREFIX = 'aether.';

export type StorageSnapshotReader = Pick<Storage, 'length' | 'key' | 'getItem'>;
export type StorageSnapshotWriter = Pick<Storage, 'setItem'>;
export type StorageSnapshotTarget = StorageSnapshotReader & StorageSnapshotWriter;

function getDefaultLocalStorage(): StorageSnapshotTarget | undefined {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : undefined;
  } catch {
    return undefined;
  }
}

export function isAetherChromeStorageKey(key: string): boolean {
  return key.startsWith(AETHER_CHROME_STORAGE_PREFIX);
}

/**
 * Snapshots all `aether.*` Chrome UI keys from localStorage before a WebView2 profile wipe.
 */
export function snapshotAetherChromeLocalStorage(
  storage: StorageSnapshotReader | undefined = getDefaultLocalStorage()
): Record<string, string> {
  const snapshot: Record<string, string> = {};
  if (!storage) return snapshot;
  try {
    for (let i = 0; i < storage.length; i += 1) {
      const key = storage.key(i);
      if (typeof key === 'string' && isAetherChromeStorageKey(key)) {
        const value = storage.getItem(key);
        if (value !== null) {
          snapshot[key] = value;
        }
      }
    }
  } catch {
    // ignore storage access errors
  }
  return snapshot;
}

/**
 * Restores previously snapshotted `aether.*` Chrome UI keys back into localStorage.
 */
export function restoreAetherChromeLocalStorage(
  snapshot: Record<string, string>,
  storage: StorageSnapshotWriter | undefined = getDefaultLocalStorage()
): number {
  if (!storage) return 0;
  let restored = 0;
  for (const [key, value] of Object.entries(snapshot)) {
    if (!isAetherChromeStorageKey(key)) continue;
    try {
      storage.setItem(key, value);
      restored += 1;
    } catch {
      // ignore storage quota errors
    }
  }
  return restored;
}

/**
 * Wraps an async storage-clearing operation so Chrome UI `aether.*` localStorage
 * preferences survive a shared WebView2Profile `privacy:clear-browsing-data` wipe.
 */
export async function preserveAetherChromeLocalStorage<T>(
  run: () => Promise<T>,
  storage: StorageSnapshotTarget | undefined = getDefaultLocalStorage()
): Promise<T> {
  const snapshot = snapshotAetherChromeLocalStorage(storage);
  try {
    return await run();
  } finally {
    restoreAetherChromeLocalStorage(snapshot, storage);
  }
}

export function rangeToMs(range?: 'hour' | 'day' | 'week' | 'all'): number | null {
  switch (range) {
    case 'hour':
      return 3_600_000;
    case 'day':
      return 86_400_000;
    case 'week':
      return 7 * 86_400_000;
    default:
      return null;
  }
}

export function normalizeOkResult(raw: unknown): { ok: boolean } {
  if (typeof raw === 'boolean') return { ok: raw };
  if (raw && typeof raw === 'object' && 'ok' in raw) {
    return { ok: Boolean((raw as { ok?: unknown }).ok) };
  }
  return { ok: Boolean(raw) };
}

export function normalizePdfResult(raw: unknown): { ok: boolean; path: string | null } {
  if (typeof raw === 'string') {
    return { ok: raw.length > 0, path: raw || null };
  }
  if (raw && typeof raw === 'object') {
    const obj = raw as { ok?: unknown; path?: unknown };
    const path = typeof obj.path === 'string' ? obj.path : null;
    return { ok: Boolean(obj.ok ?? path), path };
  }
  return { ok: false, path: null };
}

export function normalizeContextActionResult(
  raw: unknown
): { ok: boolean; path?: string } {
  if (typeof raw === 'boolean') return { ok: raw };
  if (raw && typeof raw === 'object') {
    const obj = raw as { ok?: unknown; path?: unknown };
    return {
      ok: Boolean(obj.ok),
      path: typeof obj.path === 'string' ? obj.path : undefined,
    };
  }
  return { ok: false };
}

export function normalizeScreenshotResult(
  raw: Partial<ScreenshotResult> | null | undefined,
  fallbackMode: ScreenshotMode = 'visible'
): ScreenshotResult | null {
  if (!raw || (!raw.savedPath && !raw.dataUrl)) return null;
  return {
    ok: raw.ok ?? true,
    mode: raw.mode ?? fallbackMode,
    dataUrl: raw.dataUrl ?? '',
    width: typeof raw.width === 'number' ? raw.width : 0,
    height: typeof raw.height === 'number' ? raw.height : 0,
    savedPath: raw.savedPath,
  };
}

export function stripTrackingParamsLocal(rawUrl: string): string {
  if (hasUnsafeUrlScheme(rawUrl)) return '';
  try {
    const u = new URL(rawUrl);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') {
      return rawUrl;
    }
    const stripKeys = new Set([
      'utm_source',
      'utm_medium',
      'utm_campaign',
      'utm_term',
      'utm_content',
      'utm_id',
      'fbclid',
      'gclid',
      'dclid',
      'msclkid',
      'yclid',
      'mc_cid',
      'mc_eid',
      'igshid',
      'si',
      'ref_src',
      'ref_url',
      '_hsenc',
      '_hsmi',
      'mkt_tok',
      'vero_id',
    ]);
    for (const key of Array.from(u.searchParams.keys())) {
      const lowerKey = key.toLowerCase();
      if (stripKeys.has(lowerKey) || lowerKey.startsWith('utm_')) {
        u.searchParams.delete(key);
      }
    }
    return u.toString();
  } catch {
    return rawUrl;
  }
}

export function readStorageJson<T>(key: string, fallback: T): T {
  try {
    if (typeof localStorage === 'undefined') return fallback;
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

export function writeStorageJson(key: string, value: unknown): void {
  try {
    if (typeof localStorage === 'undefined') return;
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // ignore storage quota errors
  }
}

// Track attached WebView2 message listeners and pending cleanup handlers per window so re-initializing never leaks.
const attachedWebViewListeners = new WeakMap<
  object,
  { webview: WebViewHostBridge; listener: (event: WebViewMessageListenerEvent) => void }
>();
const activeTransportCleanups = new WeakMap<object, () => void>();
const trackedTransportWindows = new Set<WeakRef<object>>();

function generateClientNonce(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    const bytes = new Uint32Array(2);
    crypto.getRandomValues(bytes);
    return `${(bytes[0] ?? 0).toString(36)}${(bytes[1] ?? 0).toString(36)}`.slice(0, 10);
  }
  return Math.random().toString(36).slice(2, 10);
}

export function resetNativeTransportRefs(): void {
  registerNativeClipboardBridge(null);
  for (const ref of trackedTransportWindows) {
    const win = ref.deref();
    if (!win) continue;
    activeTransportCleanups.get(win)?.();
    activeTransportCleanups.delete(win);
    const attached = attachedWebViewListeners.get(win);
    if (attached) {
      attached.webview.removeEventListener?.('message', attached.listener);
      attachedWebViewListeners.delete(win);
    }
    const nativeWin = win as NativeIpcWindow;
    delete nativeWin.__aetherResolve;
    delete nativeWin.__aetherEmit;
  }
  trackedTransportWindows.clear();
}

export function isNativeRustBridgeAvailable(): boolean {
  if (typeof window === 'undefined') return false;
  return typeof window.ipc?.postMessage === 'function';
}

/**
 * Native Rust + WebView2 (wry) JSON-RPC bridge implementing the full `AetherAPI`.
 * - Outgoing invokes: `window.ipc.postMessage(JSON.stringify({ id, channel, args }))`
 * - Incoming `PostWebMessageAsJson` envelopes (`window.chrome.webview` `message` event):
 *   - `{"t":"res","id":...,"ok":...,"p":...}`
 *   - `{"t":"ev","ch":...,"p":...}`
 * - Backwards-compatible fallbacks: `window.__aetherResolve(id, ok, payload)` and
 *   `window.__aetherEmit(channel, payload)`.
 */
export function createNativeRustAPI(
  ipc: { postMessage: (message: string) => void },
  targetWindow: NativeIpcWindow = window
): AetherAPI {
  if (targetWindow && typeof targetWindow === 'object') {
    activeTransportCleanups.get(targetWindow as object)?.();
  }

  let reqSeq = 0;
  const clientNonce = generateClientNonce();
  const pending = new Map<
    string,
    {
      resolve: (value: unknown) => void;
      reject: (reason: Error) => void;
      timer?: ReturnType<typeof setTimeout>;
    }
  >();
  const eventListeners = new Map<string, Set<(payload: unknown) => void>>();

  const disposePending = () => {
    for (const [id, entry] of pending.entries()) {
      pending.delete(id);
      if (entry.timer !== undefined) {
        clearTimeout(entry.timer);
      }
      entry.reject(new Error('IPC transport replaced'));
    }
    eventListeners.clear();
  };
  if (targetWindow && typeof targetWindow === 'object') {
    for (const ref of trackedTransportWindows) {
      if (!ref.deref()) {
        trackedTransportWindows.delete(ref);
      }
    }
    activeTransportCleanups.set(targetWindow as object, disposePending);
    trackedTransportWindows.add(new WeakRef(targetWindow as object));
  }

  const resolveResponse = (id: string, ok: boolean, payload: unknown) => {
    const entry = pending.get(id);
    if (!entry) return;
    pending.delete(id);
    if (entry.timer !== undefined) {
      clearTimeout(entry.timer);
    }
    if (ok) {
      entry.resolve(payload);
    } else {
      let msg = '';
      if (typeof payload === 'string') {
        msg = payload;
      } else if (payload && typeof payload === 'object' && 'message' in payload) {
        msg = String((payload as { message: unknown }).message);
      } else if (payload !== undefined) {
        try {
          msg = JSON.stringify(payload) ?? '';
        } catch {
          msg = 'Native IPC error';
        }
      }
      entry.reject(new Error(msg || 'Native IPC error'));
    }
  };

  const emitEvent = (channel: string, payload: unknown) => {
    const set = eventListeners.get(channel);
    if (!set || set.size === 0) return;
    for (const cb of Array.from(set)) {
      try {
        cb(payload);
      } catch (err) {
        console.error(`[nativeTransport] Event listener error on ${channel}:`, err);
      }
    }
  };

  targetWindow.__aetherResolve = resolveResponse;
  targetWindow.__aetherEmit = emitEvent;

  const webview = targetWindow.chrome?.webview;
  if (webview && typeof webview.addEventListener === 'function') {
    const prev = attachedWebViewListeners.get(targetWindow as object);
    if (prev && typeof prev.webview.removeEventListener === 'function') {
      prev.webview.removeEventListener('message', prev.listener);
    }

    const handleWebViewMessage = (event: WebViewMessageListenerEvent) => {
      let rawData: unknown = event?.data;
      if (typeof rawData === 'string') {
        try {
          rawData = JSON.parse(rawData);
        } catch {
          return;
        }
      }
      if (!rawData || typeof rawData !== 'object' || Array.isArray(rawData)) return;
      const msg = rawData as WebViewPostMessageEnvelope;
      if (msg.t === 'res' && typeof msg.id === 'string') {
        resolveResponse(msg.id, Boolean(msg.ok), msg.p);
      } else if (msg.t === 'ev' && typeof msg.ch === 'string') {
        emitEvent(msg.ch, msg.p);
      }
    };

    webview.addEventListener('message', handleWebViewMessage);
    attachedWebViewListeners.set(targetWindow as object, {
      webview,
      listener: handleWebViewMessage,
    });
  }

  function invoke<T>(channel: string, ...args: unknown[]): Promise<T> {
    const id = `rpc_${clientNonce}_${++reqSeq}`;
    const timeoutMs = getChannelTimeoutMs(channel);
    return new Promise<T>((resolve, reject) => {
      const timer =
        timeoutMs > 0
          ? setTimeout(() => {
              pending.delete(id);
              reject(new Error(`IPC timeout on ${channel}`));
            }, timeoutMs)
          : undefined;

      pending.set(id, {
        resolve: resolve as (v: unknown) => void,
        reject,
        timer,
      });

      try {
        ipc.postMessage(JSON.stringify({ id, channel, args }));
      } catch (err) {
        pending.delete(id);
        if (timer !== undefined) clearTimeout(timer);
        reject(err instanceof Error ? err : new Error(String(err)));
      }
    });
  }

  function subscribe<T>(channel: string, cb: (payload: T) => void): () => void {
    let set = eventListeners.get(channel);
    if (!set) {
      set = new Set();
      eventListeners.set(channel, set);
    }
    const wrapped = cb as (payload: unknown) => void;
    set.add(wrapped);
    return () => {
      const currentSet = eventListeners.get(channel);
      if (!currentSet) return;
      currentSet.delete(wrapped);
      if (currentSet.size === 0) {
        eventListeners.delete(channel);
      }
    };
  }

  const clipboardApi = {
    writeSensitive: async (text: string): Promise<boolean> => {
      if (!text) return false;
      try {
        const raw = await invoke<{ ok?: unknown } | boolean>(
          IPC_INVOKE.CLIPBOARD_WRITE_SENSITIVE,
          text
        );
        if (typeof raw === 'boolean') return raw;
        return Boolean(raw?.ok);
      } catch {
        return false;
      }
    },
    clearIfMatches: async (expected: string): Promise<boolean> => {
      if (!expected) return false;
      try {
        const raw = await invoke<{ cleared?: unknown } | boolean>(
          IPC_INVOKE.CLIPBOARD_CLEAR_IF_MATCHES,
          expected
        );
        if (typeof raw === 'boolean') return raw;
        return Boolean(raw?.cleared);
      } catch {
        return false;
      }
    },
  };
  registerNativeClipboardBridge(clipboardApi);

  return {
    app: {
      getSnapshot: () => invoke<BrowserSnapshot>(IPC_INVOKE.APP_GET_SNAPSHOT),
      getInstallStatus: () => invoke<AppInstallStatus>(IPC_INVOKE.APP_INSTALL_STATUS),
      installToWindows: (desktopShortcut = true) =>
        invoke<AppInstallStatus>(IPC_INVOKE.APP_INSTALL_WINDOWS, { desktopShortcut }),
      openDefaultApps: () => invoke<boolean>(IPC_INVOKE.APP_OPEN_DEFAULT_APPS),
    },
    window: {
      chromeReady: () => invoke<boolean>(IPC_INVOKE.CHROME_READY),
      newWindow: async (options?: { url?: string; isPrivate?: boolean; workspaceId?: string }) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.WINDOW_NEW, options ?? {})),
      startDrag: (tabId?: string) => {
        try {
          ipc.postMessage(
            JSON.stringify({
              id: `drag_${Date.now()}`,
              channel: IPC_INVOKE.WINDOW_START_DRAG,
              args: tabId ? [tabId] : [],
            })
          );
        } catch {
          // ignore
        }
      },
      minimize: () => invoke<void>(IPC_INVOKE.WINDOW_MINIMIZE),
      toggleMaximize: () => invoke<WindowState>(IPC_INVOKE.WINDOW_MAXIMIZE_TOGGLE),
      close: () => invoke<void>(IPC_INVOKE.WINDOW_CLOSE),
      toggleFullScreen: () => invoke<WindowState>(IPC_INVOKE.WINDOW_FULLSCREEN_TOGGLE),
      setInsets: (insets: ChromeLayoutInsets) => invoke<void>(IPC_INVOKE.WINDOW_SET_INSETS, insets),
      setOverlayVisible: (visible: boolean) =>
        invoke<void>(IPC_INVOKE.WINDOW_SET_OVERLAY_VISIBLE, visible),
      setOverlayCutouts: (
        rects: OverlayCutoutRect[],
        interactive: boolean,
        preserveChromeFocus?: boolean
      ) =>
        invoke<void>(IPC_INVOKE.WINDOW_SET_OVERLAY_CUTOUTS, {
          rects,
          interactive,
          preserveChromeFocus,
        }),
    },
    tabs: {
      create: (options?: CreateTabOptions) => invoke<Tab>(IPC_INVOKE.TAB_CREATE, options),
      close: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_CLOSE, tabId),
      closeToRight: async (tabId: string) => {
        const res = await invoke<number | null | undefined>(
          IPC_INVOKE.TABS_CLOSE_TO_RIGHT,
          tabId
        );
        return typeof res === 'number' ? res : 0;
      },
      closeMany: async (tabIds: string[]) => {
        const res = await invoke<number | null | undefined>(
          IPC_INVOKE.TABS_CLOSE_MANY,
          tabIds
        );
        return typeof res === 'number' ? res : 0;
      },
      activate: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_ACTIVATE, tabId),
      reopenClosed: () => invoke<Tab | null>(IPC_INVOKE.TAB_REOPEN_CLOSED),
      getClosed: async () => {
        try {
          return await invoke<ClosedTabEntry[]>(IPC_INVOKE.TABS_GET_CLOSED);
        } catch {
          return [];
        }
      },
      duplicate: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_DUPLICATE, tabId),
      togglePin: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_PIN_TOGGLE, tabId),
      toggleMute: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_MUTE_TOGGLE, tabId),
      reorder: (tabId: string, toIndexOrId: number | string, placeAfter = false) =>
        invoke<void>(IPC_INVOKE.TAB_REORDER, tabId, toIndexOrId, placeAfter),
      detachToWindow: async (
        tabId: string,
        position?: { screenX?: number; screenY?: number }
      ) =>
        normalizeOkResult(
          await invoke<unknown>(IPC_INVOKE.TAB_DETACH_TO_WINDOW, tabId, position ?? {})
        ),
      dragHover: async (active: boolean) => {
        try {
          await invoke<void>(IPC_INVOKE.TAB_DRAG_HOVER, active);
        } catch {
          // best-effort live preview hint
        }
      },
      navigate: (tabId: string, input: string) =>
        invoke<void>(IPC_INVOKE.TAB_NAVIGATE, tabId, input),
      goBack: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_GO_BACK, tabId),
      goForward: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_GO_FORWARD, tabId),
      getNavHistory: async (tabId: string, dir: 'back' | 'forward') => {
        try {
          const items = await invoke<HistoryEntry[]>(IPC_INVOKE.TAB_GET_NAV_HISTORY, tabId, dir);
          return Array.isArray(items) ? items : [];
        } catch {
          return [];
        }
      },
      reload: (tabId: string, ignoreCache?: boolean) =>
        invoke<void>(IPC_INVOKE.TAB_RELOAD, tabId, ignoreCache),
      stop: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_STOP, tabId),
      setZoom: (tabId: string, factor: number) =>
        invoke<number>(IPC_INVOKE.TAB_SET_ZOOM, tabId, factor),
      setScrollY: async (tabId: string, scrollY: number) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_SET_SCROLL_Y, tabId, scrollY);
        return Boolean(raw);
      },
      hibernate: (tabId: string) => invoke<boolean>(IPC_INVOKE.TAB_HIBERNATE, tabId),
      wake: (tabId: string) => invoke<boolean>(IPC_INVOKE.TAB_WAKE, tabId),
      hibernateInactive: () => invoke<number>(IPC_INVOKE.TAB_HIBERNATE_INACTIVE),
      findInPage: (
        tabId: string,
        text: string,
        options?: { forward?: boolean; matchCase?: boolean; findNext?: boolean }
      ) => invoke<void>(IPC_INVOKE.TAB_FIND_IN_PAGE, tabId, text, options),
      stopFind: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_STOP_FIND, tabId),
      toggleDevTools: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_TOGGLE_DEVTOOLS, tabId),
      captureScreenshot: async (tabId: string, mode?: ScreenshotMode, clip?: ScreenshotClip) => {
        const channel = mode ? IPC_INVOKE.SCREENSHOT_CAPTURE : IPC_INVOKE.TAB_CAPTURE_SCREENSHOT;
        const payload = mode
          ? clip
            ? { tabId, mode, clip }
            : { tabId, mode }
          : tabId;
        const raw = await invoke<Partial<ScreenshotResult> | null>(channel, payload);
        return normalizeScreenshotResult(raw, mode ?? 'visible');
      },
      print: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_PRINT, tabId),
      printToPdf: async (tabId: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_SAVE_PDF, tabId);
        return normalizePdfResult(raw);
      },
      getReaderContent: (tabId: string) =>
        invoke<ReaderModeContent | null>(IPC_INVOKE.TAB_GET_READER_CONTENT, tabId),
      setGroup: (tabId: string, groupId: string | null) =>
        invoke<void>(IPC_INVOKE.TAB_SET_GROUP, tabId, groupId),
      moveToWorkspace: (tabId: string, workspaceId: string) =>
        invoke<void>(IPC_INVOKE.TAB_MOVE_TO_WORKSPACE, tabId, workspaceId),
      togglePip: async (tabId: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_PIP, tabId);
        if (raw && typeof raw === 'object') {
          const obj = raw as { ok?: unknown; error?: unknown };
          return {
            ok: Boolean(obj.ok),
            ...(typeof obj.error === 'string' ? { error: obj.error } : {}),
          };
        }
        return normalizeOkResult(raw);
      },
      translate: (tabId: string, targetLang: string) =>
        invoke<void>(IPC_INVOKE.TAB_TRANSLATE, tabId, targetLang),
      translateInPlace: async (tabId: string, targetLang: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_TRANSLATE_IN_PLACE, {
          tabId,
          targetLang,
        });
        if (raw && typeof raw === 'object') {
          const obj = raw as { ok?: unknown; count?: unknown };
          return {
            ok: Boolean(obj.ok ?? true),
            count: typeof obj.count === 'number' ? obj.count : undefined,
          };
        }
        return normalizeOkResult(raw);
      },
      translateRestore: async (tabId: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_TRANSLATE_RESTORE, { tabId });
        return normalizeOkResult(raw);
      },
      translateText: (text: string, targetLang: string) =>
        invoke<{ ok?: boolean; translatedText?: string }>(IPC_INVOKE.TRANSLATE_TEXT, {
          text,
          targetLang,
        }),
      contextAction: async (tabId: string, action: string, payload?: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_CONTEXT_ACTION, {
          tabId,
          action,
          payload,
        });
        return normalizeContextActionResult(raw);
      },
      copyCleanUrl: async (tabId: string, fallbackUrl = '') => {
        let fallbackClean = '';
        try {
          const res = await invoke<string | { ok?: boolean; url?: string }>(
            IPC_INVOKE.TAB_COPY_CLEAN_URL,
            { tabId }
          );
          if (typeof res === 'string' && res && !hasUnsafeUrlScheme(res)) return res;
          if (res && typeof res === 'object' && res.url && !hasUnsafeUrlScheme(res.url)) {
            if (res.ok !== false) return res.url;
            fallbackClean = res.url;
          }
        } catch {
          // fallback below
        }
        const clean = fallbackClean || stripTrackingParamsLocal(fallbackUrl);
        if (!clean) return '';
        if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(clean);
          return clean;
        }
        throw new Error('Clipboard write unavailable');
      },
      viewSource: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_VIEW_SOURCE, tabId),
      archiveToday: async (olderThanHours?: number) => {
        const res = await invoke<number | { count?: number } | null>(
          IPC_INVOKE.TABS_ARCHIVE_TODAY,
          olderThanHours !== undefined ? { olderThanHours } : {}
        );
        if (typeof res === 'number') return res;
        if (res && typeof res === 'object' && typeof res.count === 'number') return res.count;
        return 0;
      },
      setPinTier: (tabId: string, pinTier: TabPinTier, essentialContainerId?: string) =>
        invoke<Tab | null>(IPC_INVOKE.TAB_SET_PIN_TIER, {
          tabId,
          pinTier,
          ...(essentialContainerId !== undefined ? { essentialContainerId } : {}),
        }),
      setFolder: (tabId: string, folderId: string | null) =>
        invoke<Tab | null>(IPC_INVOKE.TAB_SET_FOLDER, { tabId, folderId }),
    },
    folders: {
      upsert: (folder: TabFolder) => invoke<TabFolder[]>(IPC_INVOKE.FOLDERS_UPSERT, folder),
      delete: (folderId: string) => invoke<TabFolder[]>(IPC_INVOKE.FOLDERS_DELETE, folderId),
    },
    zoom: {
      get: async (origin: string) => {
        const res = await invoke<number | null | undefined>(IPC_INVOKE.ZOOM_GET, origin);
        return typeof res === 'number' && Number.isFinite(res) ? res : 1.0;
      },
      set: async (origin: string, factor: number) => {
        const res = await invoke<number | null | undefined>(IPC_INVOKE.ZOOM_SET, origin, factor);
        return typeof res === 'number' && Number.isFinite(res) ? res : factor;
      },
    },
    screenshot: {
      capture: async (mode: ScreenshotMode, clip?: ScreenshotClip) => {
        const raw = clip
          ? await invoke<Partial<ScreenshotResult> | null>(IPC_INVOKE.SCREENSHOT_CAPTURE, mode, clip)
          : await invoke<Partial<ScreenshotResult> | null>(IPC_INVOKE.SCREENSHOT_CAPTURE, mode);
        return normalizeScreenshotResult(raw, mode);
      },
    },
    groups: {
      create: (name: string, color: TabGroupColor, workspaceId?: string) =>
        invoke<TabGroup>(IPC_INVOKE.GROUP_CREATE, name, color, workspaceId),
      update: (
        groupId: string,
        patch: Partial<Pick<TabGroup, 'name' | 'color' | 'collapsed'>>
      ) => invoke<TabGroup | null>(IPC_INVOKE.GROUP_UPDATE, groupId, patch),
      delete: (groupId: string) => invoke<void>(IPC_INVOKE.GROUP_DELETE, groupId),
    },
    workspaces: {
      create: (
        name: string,
        icon: string,
        color: TabGroupColor,
        isPrivate?: boolean,
        strictIsolation?: boolean,
        themeOverride?: ThemeMode | '',
        accentOverride?: string
      ) =>
        invoke<Workspace>(
          IPC_INVOKE.WORKSPACE_CREATE,
          name,
          icon,
          color,
          isPrivate,
          strictIsolation,
          ...(themeOverride !== undefined || accentOverride !== undefined
            ? [themeOverride ?? '', accentOverride ?? '']
            : [])
        ),
      switch: (workspaceId: string, targetTabId?: string) =>
        targetTabId
          ? invoke<void>(IPC_INVOKE.WORKSPACE_SWITCH, workspaceId, targetTabId)
          : invoke<void>(IPC_INVOKE.WORKSPACE_SWITCH, workspaceId),
      update: (
        workspaceId: string,
        patch: Partial<Omit<WorkspaceUpdate, 'id'>>
      ) => invoke<Workspace | null>(IPC_INVOKE.WORKSPACE_UPDATE, workspaceId, patch),
      delete: (workspaceId: string) => invoke<void>(IPC_INVOKE.WORKSPACE_DELETE, workspaceId),
      setRoutingRules: (workspaceId: string, rules: SpaceRoutingRule[]) =>
        invoke<Workspace | null>(IPC_INVOKE.WORKSPACE_SET_ROUTING_RULES, { workspaceId, rules }),
      testRoute: (url: string, currentWorkspaceId?: string, openerTabId?: string | null) =>
        invoke<SpaceRouteTestResult>(IPC_INVOKE.WORKSPACE_TEST_ROUTE, {
          url,
          currentWorkspaceId,
          openerTabId,
        }),
      lock: async (workspaceId: string) => {
        const raw = await invoke<{ ok?: boolean; locked?: boolean } | boolean>(
          IPC_INVOKE.WORKSPACE_LOCK,
          workspaceId
        );
        if (typeof raw === 'boolean') return { ok: raw, locked: raw };
        return { ok: Boolean(raw?.ok ?? true), locked: Boolean(raw?.locked ?? true) };
      },
      unlock: async (workspaceId: string) => {
        const raw = await invoke<{ ok?: boolean; locked?: boolean } | boolean>(
          IPC_INVOKE.WORKSPACE_UNLOCK,
          workspaceId
        );
        if (typeof raw === 'boolean') return { ok: raw, locked: !raw };
        return { ok: Boolean(raw?.ok ?? true), locked: Boolean(raw?.locked ?? false) };
      },
    },
    splitView: {
      enable: (leftTabId?: string, rightTabId?: string) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_ENABLE, leftTabId, rightTabId),
      disable: () => invoke<SplitViewState>(IPC_INVOKE.SPLIT_DISABLE),
      setRatio: (ratio: number) => invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_RATIO, ratio),
      swap: () => invoke<SplitViewState>(IPC_INVOKE.SPLIT_SWAP),
      setActivePane: (pane: 'left' | 'right') =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_ACTIVE_PANE, pane),
      setLayout: (layout: SplitLayoutPreset) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_LAYOUT, layout),
      setPanes: (panes: SplitPaneSlot[]) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_PANES, panes),
      setRatios: (ratios: { ratio?: number; secondaryRatio?: number; crossRatio?: number }) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_RATIOS, ratios),
    },
    glance: {
      open: (url: string, sourceTabId?: string | null) =>
        invoke<GlanceState>(IPC_INVOKE.GLANCE_OPEN, { url, sourceTabId }),
      close: () => invoke<GlanceState>(IPC_INVOKE.GLANCE_CLOSE),
      promoteToTab: () => invoke<Tab | null>(IPC_INVOKE.GLANCE_PROMOTE_TO_TAB),
      promoteToSplit: () => invoke<SplitViewState>(IPC_INVOKE.GLANCE_PROMOTE_TO_SPLIT),
    },
    omnibox: {
      suggest: (query: string) => invoke<OmniboxSuggestion[]>(IPC_INVOKE.OMNIBOX_SUGGEST, query),
    },
    bookmarks: {
      list: () => invoke<Bookmark[]>(IPC_INVOKE.BOOKMARKS_LIST),
      add: (bookmark: Omit<Bookmark, 'id' | 'createdAt'>) =>
        invoke<Bookmark>(IPC_INVOKE.BOOKMARKS_ADD, bookmark),
      remove: (id: string) => invoke<boolean>(IPC_INVOKE.BOOKMARKS_REMOVE, id),
      update: (id: string, patch: Partial<Pick<Bookmark, 'title' | 'url' | 'folder'>>) =>
        invoke<Bookmark | null>(IPC_INVOKE.BOOKMARKS_UPDATE, id, patch),
      reorder: (orderedIds: string[]) =>
        invoke<Bookmark[]>(IPC_INVOKE.BOOKMARKS_REORDER, orderedIds),
      renameFolder: (oldName: string, newName: string) =>
        invoke<Bookmark[]>(IPC_INVOKE.BOOKMARKS_RENAME_FOLDER, { oldName, newName }),
      deleteFolder: (name: string) =>
        invoke<Bookmark[]>(IPC_INVOKE.BOOKMARKS_DELETE_FOLDER, { name }),
      isBookmarked: (url: string) => invoke<boolean>(IPC_INVOKE.BOOKMARKS_IS_BOOKMARKED, url),
      exportHtml: () => invoke<string>(IPC_INVOKE.BOOKMARKS_EXPORT_HTML),
      importHtml: (html: string) => invoke<number>(IPC_INVOKE.BOOKMARKS_IMPORT_HTML, html),
    },
    history: {
      query: (search?: string, limit?: number, workspaceId?: string | null) =>
        invoke<HistoryEntry[]>(IPC_INVOKE.HISTORY_QUERY, search, limit, workspaceId ?? undefined),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.HISTORY_DELETE, id),
      deleteDomain: (domain: string, workspaceId?: string | null) =>
        workspaceId === undefined
          ? invoke<number>(IPC_INVOKE.HISTORY_DELETE_DOMAIN, domain)
          : invoke<number>(IPC_INVOKE.HISTORY_DELETE_DOMAIN, domain, workspaceId ?? null),
      deleteBatch: (ids: string[]) => invoke<number>(IPC_INVOKE.HISTORY_DELETE_BATCH, ids),
      clear: (range?: 'hour' | 'day' | 'week' | 'all', workspaceId?: string | null) =>
        invoke<void>(IPC_INVOKE.HISTORY_CLEAR, range, workspaceId ?? undefined),
    },
    downloads: {
      list: () => invoke<DownloadItem[]>(IPC_INVOKE.DOWNLOADS_LIST),
      pause: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_PAUSE, id),
      resume: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_RESUME, id),
      cancel: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_CANCEL, id),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_DELETE, id),
      open: (id: string, confirmDangerous?: boolean) =>
        confirmDangerous !== undefined
          ? invoke<boolean>(IPC_INVOKE.DOWNLOADS_OPEN, id, confirmDangerous)
          : invoke<boolean>(IPC_INVOKE.DOWNLOADS_OPEN, id),
      showInFolder: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_SHOW_IN_FOLDER, id),
      clearCompleted: () => invoke<void>(IPC_INVOKE.DOWNLOADS_CLEAR_COMPLETED),
    },
    shell: {
      showFileInFolder: (filePath: string) =>
        invoke<boolean>(IPC_INVOKE.SHELL_SHOW_FILE_IN_FOLDER, filePath),
    },
    dialog: {
      pickFolder: async (initialDir?: string): Promise<FolderPickResult> => {
        const raw = await invoke<{ canceled?: boolean; path?: string | null } | null>(
          IPC_INVOKE.DIALOG_PICK_FOLDER,
          { initialDir }
        );
        const path = typeof raw?.path === 'string' && raw.path.length > 0 ? raw.path : undefined;
        return {
          canceled: raw?.canceled ?? !path,
          path,
        };
      },
    },
    settings: {
      get: () => invoke<BrowserSettings>(IPC_INVOKE.SETTINGS_GET),
      update: (patch: Partial<BrowserSettings>) =>
        invoke<BrowserSettings>(IPC_INVOKE.SETTINGS_UPDATE, patch),
    },
    performance: {
      getMetrics: () => invoke<SystemMetrics>(IPC_INVOKE.PERF_GET_METRICS),
      setEcoMode: (mode: EcoMode) => invoke<EcoPolicy>(IPC_INVOKE.PERF_SET_ECO_MODE, mode),
      updateEcoPolicy: (patch: Partial<EcoPolicy>) =>
        invoke<EcoPolicy>(IPC_INVOKE.PERF_UPDATE_ECO_POLICY, patch),
      updateLimiter: (patch: Partial<ResourceLimiterConfig>) =>
        invoke<ResourceLimiterConfig>(IPC_INVOKE.PERF_UPDATE_LIMITER, patch),
      trimMemory: async () => {
        const raw = await invoke<unknown>(IPC_INVOKE.PERF_TRIM_MEMORY);
        if (raw && typeof raw === 'object') {
          const obj = raw as { ok?: unknown; freedMB?: unknown };
          return {
            ok: Boolean(obj.ok ?? true),
            freedMB: typeof obj.freedMB === 'number' ? obj.freedMB : undefined,
          };
        }
        return normalizeOkResult(raw);
      },
      killTab: (tabId: string) => invoke<boolean>(IPC_INVOKE.PERF_KILL_TAB, tabId),
      setTelemetryActive: async (active: boolean) => {
        const raw = await invoke<unknown>(IPC_INVOKE.PERF_SET_TELEMETRY_ACTIVE, active);
        return Boolean(raw);
      },
    },
    security: {
      getShieldConfig: () => invoke<ShieldConfig>(IPC_INVOKE.SECURITY_GET_SHIELD_CONFIG),
      updateShieldConfig: (patch: Partial<ShieldConfig>) =>
        invoke<ShieldConfig>(IPC_INVOKE.SECURITY_UPDATE_SHIELD_CONFIG, patch),
      setSiteOverride: (host: string, override: Partial<SiteShieldOverride> | null) =>
        invoke<ShieldConfig>(IPC_INVOKE.SECURITY_SET_SITE_OVERRIDE, host, override),
      toggleWhitelist: (origin: string) =>
        invoke<boolean>(IPC_INVOKE.SECURITY_TOGGLE_WHITELIST, origin),
      toggleForgetfulDomain: (domain: string) =>
        invoke<ForgetfulDomainToggleResult>(IPC_INVOKE.SECURITY_TOGGLE_FORGETFUL_DOMAIN, domain),
      getShieldStats: () => invoke<ShieldStats>(IPC_INVOKE.SECURITY_GET_SHIELD_STATS),
      resetShieldStats: () => invoke<void>(IPC_INVOKE.SECURITY_RESET_SHIELD_STATS),
      getSiteInfo: (url: string, tabId?: string) =>
        invoke<SiteSecurityInfo>(IPC_INVOKE.SECURITY_GET_SITE_INFO, url, tabId),
      getPermissions: (origin?: string) =>
        invoke<SitePermissionRecord[]>(IPC_INVOKE.SECURITY_GET_PERMISSIONS, origin),
      setPermission: (
        origin: string,
        permission: PermissionType,
        decision: PermissionDecision
      ) => invoke<void>(IPC_INVOKE.SECURITY_SET_PERMISSION, origin, permission, decision),
      respondPermissionPrompt: async (payload: PermissionPromptResponsePayload) => {
        const raw = await invoke<unknown>(IPC_INVOKE.SECURITY_RESPOND_PERMISSION_PROMPT, payload);
        return normalizeOkResult(raw);
      },
      clearPermissions: (origin?: string) =>
        invoke<void>(IPC_INVOKE.SECURITY_CLEAR_PERMISSIONS, origin),
      allowCertBypass: async (originUrl: string) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.SECURITY_ALLOW_CERT_BYPASS, originUrl)),
      clearBrowsingData: async (options: ClearBrowsingDataOptions) => {
        const normalized: ClearBrowsingDataOptions = {
          ...options,
          localStorage: options.localStorage ?? options.storage ?? false,
          rangeMs: options.rangeMs !== undefined ? options.rangeMs : rangeToMs(options.range),
        };
        const clearsLocalStorage = Boolean(normalized.localStorage || normalized.storage);
        if (clearsLocalStorage) {
          await preserveAetherChromeLocalStorage(() =>
            invoke<unknown>(IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA, normalized)
          );
          return;
        }
        await invoke<unknown>(IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA, normalized);
      },
      clearSiteData: async (origin: string, partition?: string) => {
        await invoke<unknown>(IPC_INVOKE.SECURITY_CLEAR_SITE_DATA, origin, partition);
      },
      panicBurn: async () => {
        const raw = await invoke<unknown>(IPC_INVOKE.SECURITY_PANIC_BURN);
        return normalizeOkResult(raw);
      },
      getAudit: () => invoke<SecurityAuditSummary>(IPC_INVOKE.SECURITY_GET_AUDIT),
      getFilterLists: async () => {
        try {
          const res = await invoke<FilterListsStatus>(IPC_INVOKE.SHIELD_GET_FILTER_LISTS);
          if (res && Array.isArray(res.lists)) return res;
        } catch {
          // fallback
        }
        return { totalRules: 0, lists: [] };
      },
      updateFilterLists: () =>
        invoke<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>(
          IPC_INVOKE.SHIELD_UPDATE_FILTER_LISTS
        ),
      setFilterListEnabled: (id: string, enabled: boolean) =>
        invoke<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>(
          IPC_INVOKE.SHIELD_SET_FILTER_LIST_ENABLED,
          id,
          enabled
        ),
      addCustomFilterUrl: (url: string) =>
        invoke<{ ok?: boolean; id?: string; totalRules?: number; lists?: FilterListInfo[] }>(
          IPC_INVOKE.SHIELD_ADD_CUSTOM_FILTER_URL,
          url
        ),
      removeCustomFilterUrl: (url: string) =>
        invoke<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>(
          IPC_INVOKE.SHIELD_REMOVE_CUSTOM_FILTER_URL,
          url
        ),
    },
    vault: {
      getStatus: () => invoke<VaultStatus>(IPC_INVOKE.VAULT_GET_STATUS),
      setup: (masterPassword: string) => invoke<boolean>(IPC_INVOKE.VAULT_SETUP, masterPassword),
      unlock: (masterPassword: string) => invoke<boolean>(IPC_INVOKE.VAULT_UNLOCK, masterPassword),
      lock: () => invoke<void>(IPC_INVOKE.VAULT_LOCK),
      setAutoLock: (minutes: number) =>
        invoke<VaultStatus>(IPC_INVOKE.VAULT_SET_AUTO_LOCK, minutes),
      changeMasterPassword: (currentPassword: string, newPassword: string) =>
        invoke<{ ok: boolean; error?: string }>(
          IPC_INVOKE.VAULT_CHANGE_MASTER_PASSWORD,
          currentPassword,
          newPassword
        ),
      list: (origin?: string) => invoke<VaultEntrySummary[]>(IPC_INVOKE.VAULT_LIST, origin),
      get: (id: string) => invoke<VaultEntry | null>(IPC_INVOKE.VAULT_GET, id),
      save: (entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string }) =>
        invoke<VaultEntrySummary>(IPC_INVOKE.VAULT_SAVE, entry),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_DELETE, id),
      generatePassword: (length?: number, options?: PasswordGenOptions) =>
        invoke<string>(IPC_INVOKE.VAULT_GENERATE_PASSWORD, length, options),
      getTotp: (id: string) => invoke<TotpCode | null>(IPC_INVOKE.VAULT_TOTP, id),
      getHealth: () => invoke<VaultHealthReport>(IPC_INVOKE.VAULT_HEALTH),
      checkBreaches: () => invoke<VaultBreachReport>(IPC_INVOKE.VAULT_CHECK_BREACHES),
      commitPrompt: (promptId: string, username?: string, title?: string) =>
        invoke<VaultCommitPromptResult>(
          IPC_INVOKE.VAULT_COMMIT_PROMPT,
          promptId,
          username,
          title
        ),
      dismissPrompt: () => invoke<void>(IPC_INVOKE.VAULT_DISMISS_PROMPT),
      fillTab: (tabId: string, entryId: string) =>
        invoke<{ ok: boolean }>(IPC_INVOKE.VAULT_FILL_TAB, tabId, entryId),
      getAutofillState: (tabId?: string) =>
        invoke<VaultAutofillStatePayload>(IPC_INVOKE.VAULT_AUTOFILL_STATE, tabId),
      helloStatus: () => invoke<VaultHelloStatus>(IPC_INVOKE.VAULT_HELLO_STATUS),
      helloEnable: (masterPassword?: string, clearOnLock?: boolean) =>
        invoke<VaultHelloStatus>(
          IPC_INVOKE.VAULT_HELLO_ENABLE,
          ...(clearOnLock !== undefined
            ? [masterPassword ?? '', clearOnLock]
            : masterPassword !== undefined
              ? [masterPassword]
              : [])
        ),
      helloDisable: () => invoke<VaultHelloStatus>(IPC_INVOKE.VAULT_HELLO_DISABLE),
      unlockHello: () => invoke<boolean>(IPC_INVOKE.VAULT_UNLOCK_HELLO),
      getCards: () => invoke<VaultCardSummary[]>(IPC_INVOKE.VAULT_GET_CARDS),
      getCard: (id: string) => invoke<VaultCard | null>(IPC_INVOKE.VAULT_GET_CARD, id),
      saveCard: (card: VaultCardInput) => invoke<VaultCardSummary>(IPC_INVOKE.VAULT_SAVE_CARD, card),
      deleteCard: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_DELETE_CARD, id),
      getAddresses: () => invoke<VaultAddress[]>(IPC_INVOKE.VAULT_GET_ADDRESSES),
      saveAddress: (address: VaultAddressInput) =>
        invoke<VaultAddress>(IPC_INVOKE.VAULT_SAVE_ADDRESS, address),
      deleteAddress: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_DELETE_ADDRESS, id),
      autofillInline: (payload: { tabId?: string; kind: InlineAutofillKind; itemId?: string }) =>
        invoke<InlineAutofillResult>(IPC_INVOKE.VAULT_AUTOFILL_INLINE, payload),
      passkeysList: (rpId?: string) =>
        invoke<VaultPasskeySummary[]>(
          IPC_INVOKE.VAULT_PASSKEYS_LIST,
          ...(rpId !== undefined ? [{ rpId }] : [])
        ),
      sshList: (workspaceId?: string) =>
        invoke<VaultSshKeySummary[]>(
          IPC_INVOKE.VAULT_SSH_LIST,
          ...(workspaceId !== undefined ? [{ workspaceId }] : [])
        ),
    },
    extensions: {
      list: () => invoke<ExtensionsManifest>(IPC_INVOKE.EXTENSIONS_LIST),
      installUnpacked: (path?: string) =>
        path
          ? invoke<ExtensionInstallResult>(IPC_INVOKE.EXTENSIONS_INSTALL_UNPACKED, { path })
          : invoke<ExtensionInstallResult>(IPC_INVOKE.EXTENSIONS_INSTALL_UNPACKED),
      installArchive: (path?: string) =>
        path
          ? invoke<ExtensionInstallResult>(IPC_INVOKE.EXTENSIONS_INSTALL_ARCHIVE, { path })
          : invoke<ExtensionInstallResult>(IPC_INVOKE.EXTENSIONS_INSTALL_ARCHIVE),
      toggle: (id: string, enabled: boolean) =>
        invoke<ExtensionsManifest>(IPC_INVOKE.EXTENSIONS_TOGGLE, { id, enabled }),
      remove: (id: string) => invoke<ExtensionsManifest>(IPC_INVOKE.EXTENSIONS_REMOVE, id),
      pin: (id: string, pinned: boolean) =>
        invoke<ExtensionsManifest>(IPC_INVOKE.EXTENSIONS_PIN, { id, pinned }),
    },
    profiles: {
      list: () => invoke<ProfilesManifest>(IPC_INVOKE.PROFILES_LIST),
      create: (payload: string | { name: string; avatarColor?: string; avatarEmoji?: string }) =>
        invoke<BrowserProfile>(IPC_INVOKE.PROFILES_CREATE, payload),
      update: (patch: { id: string; name?: string; avatarColor?: string; avatarEmoji?: string }) =>
        invoke<BrowserProfile>(IPC_INVOKE.PROFILES_UPDATE, patch),
      delete: (id: string) => invoke<ProfilesManifest>(IPC_INVOKE.PROFILES_DELETE, id),
      switch: (id: string) => invoke<ProfileSwitchResult>(IPC_INVOKE.PROFILES_SWITCH, id),
    },
    sidebar: {
      getState: () => invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_GET_STATE),
      openApp: (payload: { appId: string; url: string; width?: number }) =>
        invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_OPEN_APP, payload),
      closeApp: () => invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_CLOSE_APP),
      resize: (width: number) => invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_RESIZE, width),
      navigate: (url: string) => invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_NAVIGATE, url),
    },
    boosts: {
      list: async () => {
        try {
          const raw = await invoke<Record<string, Partial<SiteBoostConfig>>>(
            IPC_INVOKE.BOOSTS_LIST
          );
          if (raw && typeof raw === 'object') {
            const out: Record<string, SiteBoostConfig> = {};
            for (const [origin, cfg] of Object.entries(raw)) {
              out[origin] = normalizeBoostConfig(origin, cfg);
            }
            return out;
          }
        } catch (err) {
          console.warn('[aetherClient] boosts.list failed, falling back to local cache:', err);
        }
        return readStorageJson<Record<string, SiteBoostConfig>>(BOOSTS_STORAGE_KEY, {});
      },
      save: async (origin: string, config: SiteBoostConfig) => {
        const normalized = normalizeBoostConfig(origin, config);
        try {
          await invoke<void>(IPC_INVOKE.BOOSTS_SAVE, { origin, config: normalized });
          const local = readStorageJson<Record<string, SiteBoostConfig>>(BOOSTS_STORAGE_KEY, {});
          local[origin] = normalized;
          writeStorageJson(BOOSTS_STORAGE_KEY, local);
        } catch (err) {
          console.error('[aetherClient] boosts.save failed:', err);
          throw err;
        }
      },
      delete: async (origin: string) => {
        try {
          await invoke<void>(IPC_INVOKE.BOOSTS_DELETE, origin);
          const local = readStorageJson<Record<string, SiteBoostConfig>>(BOOSTS_STORAGE_KEY, {});
          delete local[origin];
          writeStorageJson(BOOSTS_STORAGE_KEY, local);
        } catch (err) {
          console.error('[aetherClient] boosts.delete failed:', err);
          throw err;
        }
      },
      apply: async (tabId: string, css: string) => {
        try {
          await invoke<void>(IPC_INVOKE.TAB_APPLY_BOOST, { tabId, css });
        } catch (err) {
          console.error('[aetherClient] boosts.apply failed:', err);
          throw err;
        }
      },
      startZapper: (tabId?: string) =>
        invoke<{ ok: boolean; active?: boolean; error?: string }>(
          IPC_INVOKE.BOOST_START_ZAPPER,
          tabId ? { tabId } : {}
        ),
      stopZapper: (tabId?: string) =>
        invoke<{ ok: boolean; active?: boolean }>(
          IPC_INVOKE.BOOST_STOP_ZAPPER,
          tabId ? { tabId } : {}
        ),
    },
    readingList: {
      list: async () => {
        try {
          return await invoke<ReadingListItem[]>(IPC_INVOKE.READING_LIST_LIST);
        } catch {
          return readStorageJson<ReadingListItem[]>(READING_LIST_KEY, []);
        }
      },
      add: async (item) => invoke<ReadingListItem>(IPC_INVOKE.READING_LIST_ADD, item),
      toggleRead: async (id) => {
        await invoke<void>(IPC_INVOKE.READING_LIST_TOGGLE_READ, id);
      },
      delete: async (id) => {
        await invoke<void>(IPC_INVOKE.READING_LIST_DELETE, id);
      },
    },
    notes: {
      get: async () => {
        const res = await invoke<string | { text?: string }>(IPC_INVOKE.NOTES_GET);
        return typeof res === 'string' ? res : res?.text ?? '';
      },
      save: async (text) => {
        await invoke<void>(IPC_INVOKE.NOTES_SAVE, text);
      },
    },
    sessions: {
      list: async () => {
        try {
          const res = await invoke<SessionSnapshot[]>(IPC_INVOKE.SESSIONS_LIST);
          if (Array.isArray(res)) return res;
        } catch {
          // fallback
        }
        return readStorageJson<SessionSnapshot[]>(SESSIONS_STORAGE_KEY, []);
      },
      save: async (name, fallbackTabs) =>
        invoke<SessionSnapshot | null>(IPC_INVOKE.SESSIONS_SAVE, name, fallbackTabs),
      restore: async (id) => {
        await invoke<void>(IPC_INVOKE.SESSIONS_RESTORE, id);
      },
      delete: async (id) => {
        await invoke<void>(IPC_INVOKE.SESSIONS_DELETE, id);
      },
      restoreCrash: async () => {
        const raw = await invoke<unknown>(IPC_INVOKE.SESSION_RESTORE_CRASH);
        if (raw && typeof raw === 'object') {
          const obj = raw as { ok?: unknown; restoredCount?: unknown };
          return {
            ok: Boolean(obj.ok),
            restoredCount:
              typeof obj.restoredCount === 'number' ? obj.restoredCount : undefined,
          };
        }
        return normalizeOkResult(raw);
      },
    },
    importer: {
      detect: () => invoke<DetectedBrowser[]>(IPC_INVOKE.IMPORTER_DETECT),
      run: (
        browserIdOrOptions: string | (ImportOptions & { browserId: string }),
        options?: ImportOptions
      ) => {
        const payload =
          typeof browserIdOrOptions === 'string'
            ? { browserId: browserIdOrOptions, ...(options ?? {}) }
            : browserIdOrOptions;
        return invoke<ImportResult>(IPC_INVOKE.IMPORTER_RUN, payload);
      },
    },
    media: {
      list: () => invoke<MediaSessionInfo[]>(IPC_INVOKE.MEDIA_LIST),
      control: async (tabId, action) => {
        const raw = await invoke<unknown>(IPC_INVOKE.MEDIA_CONTROL, { tabId, action });
        return normalizeOkResult(raw);
      },
      redockPip: (tabId: string) =>
        invoke<{ ok: boolean; tabId?: string; workspaceId?: string; error?: string }>(
          IPC_INVOKE.MEDIA_REDOCK_PIP,
          { tabId }
        ),
    },
    ai: {
      chat: (
        messages: AiChatMessage[],
        options?: {
          tabId?: string;
          includePageContext?: boolean;
          draftConfig?: AiDraftConfig;
          requestId?: string;
        },
        draftConfig?: AiDraftConfig
      ) => {
        const resolvedDraft = draftConfig ?? options?.draftConfig;
        return invoke<AiChatResponse>(IPC_INVOKE.AI_CHAT, {
          messages,
          ...(options ?? {}),
          ...(resolvedDraft ? { draftConfig: resolvedDraft } : {}),
        });
      },
      chatStream: (
        messages: AiChatMessage[],
        options?: {
          tabId?: string;
          includePageContext?: boolean;
          summarizeLang?: string;
          draftConfig?: AiDraftConfig;
          requestId?: string;
        },
        draftConfig?: AiDraftConfig
      ) => {
        const resolvedDraft = draftConfig ?? options?.draftConfig;
        return invoke<AiStreamStartResponse>(IPC_INVOKE.AI_CHAT_STREAM, {
          messages,
          ...(options ?? {}),
          ...(resolvedDraft ? { draftConfig: resolvedDraft } : {}),
        });
      },
      summarizeTab: (tabId: string, language?: string) =>
        invoke<AiChatResponse>(IPC_INVOKE.AI_SUMMARIZE_TAB, { tabId, language }),
      listModels: (endpoint?: string) =>
        invoke<AiModelsResponse>(IPC_INVOKE.AI_LIST_MODELS, { endpoint }),
      cancel: async (requestId?: string) => {
        const raw = await invoke<unknown>(
          IPC_INVOKE.AI_CANCEL,
          requestId !== undefined ? { requestId } : {}
        );
        if (typeof raw === 'boolean') return raw;
        return normalizeOkResult(raw).ok;
      },
    },
    updater: {
      getState: () => invoke<AppUpdateState>(IPC_INVOKE.UPDATER_GET_STATE),
      check: () => invoke<AppUpdateState>(IPC_INVOKE.UPDATER_CHECK),
      download: () => invoke<AppUpdateState>(IPC_INVOKE.UPDATER_DOWNLOAD),
      installAndRestart: () =>
        invoke<{ ok: boolean }>(IPC_INVOKE.UPDATER_INSTALL_AND_RESTART),
    },
    tunnel: {
      getStatus: () => invoke<TunnelStatus>(IPC_INVOKE.TUNNEL_GET_STATUS),
      getConfig: () => invoke<TunnelConfig>(IPC_INVOKE.TUNNEL_GET_CONFIG),
      setMode: (mode: TunnelMode) => invoke<TunnelStatus>(IPC_INVOKE.TUNNEL_SET_MODE, mode),
      updateConfig: (patch: Partial<TunnelConfig>) =>
        invoke<TunnelStatus>(IPC_INVOKE.TUNNEL_UPDATE_CONFIG, patch),
      newTorCircuit: async () =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.TUNNEL_NEW_TOR_CIRCUIT)),
      testConnection: () => invoke<TunnelTestResult>(IPC_INVOKE.TUNNEL_TEST_CONNECTION),
    },
    shortcuts: {
      setRecording: async (recording: boolean) => {
        await invoke<void>(IPC_INVOKE.SHORTCUTS_SET_RECORDING, recording);
      },
    },
    clipboard: clipboardApi,
    sync: {
      getStatus: () => invoke<SyncStatus>(IPC_INVOKE.SYNC_GET_STATUS),
      setupKey: (passphraseOrSecret: string, isRecoverySecret = false) =>
        invoke<SyncSetupResult>(IPC_INVOKE.SYNC_SETUP_KEY, passphraseOrSecret, isRecoverySecret),
      configure: (config: SyncConfigPatch) => invoke<SyncStatus>(IPC_INVOKE.SYNC_CONFIGURE, config),
      exportBundle: (filePath: string, passphrase?: string) =>
        invoke<SyncOperationResult>(
          IPC_INVOKE.SYNC_EXPORT_BUNDLE,
          filePath,
          ...(passphrase !== undefined ? [passphrase] : [])
        ),
      importBundle: (filePath: string, passphrase?: string) =>
        invoke<SyncOperationResult>(
          IPC_INVOKE.SYNC_IMPORT_BUNDLE,
          filePath,
          ...(passphrase !== undefined ? [passphrase] : [])
        ),
      runNow: () => invoke<SyncOperationResult>(IPC_INVOKE.SYNC_RUN_NOW),
      disconnect: (wipeLocalState = false) =>
        invoke<SyncStatus>(IPC_INVOKE.SYNC_DISCONNECT, wipeLocalState),
      createPairing: () => invoke<SyncPairingResult>(IPC_INVOKE.SYNC_CREATE_PAIRING),
      joinPairing: (code: string) => invoke<SyncOperationResult>(IPC_INVOKE.SYNC_JOIN_PAIRING, code),
      setTier: (
        tier: SyncTier,
        config?: { byocProvider?: ByocProvider; byocPath?: string; endpointUrl?: string }
      ) => invoke<SyncStatus>(IPC_INVOKE.SYNC_SET_TIER, { tier, ...(config ?? {}) }),
      byocPickFolder: (initialDir?: string) =>
        invoke<FolderPickResult>(
          IPC_INVOKE.SYNC_BYOC_PICK_FOLDER,
          initialDir ? { initialDir } : {}
        ),
      byocSyncNow: (folderPath?: string) =>
        invoke<
          SyncOperationResult & {
            deltasPulled?: number;
            deltaPushed?: string | null;
            checkpointApplied?: string | null;
          }
        >(IPC_INVOKE.SYNC_BYOC_SYNC_NOW, folderPath ? { folderPath } : {}),
    },
    pilot: {
      setPosture: (posture: AiPosture) =>
        invoke<PilotStatus>(IPC_INVOKE.PILOT_SET_POSTURE, posture),
      getStatus: () => invoke<PilotStatus>(IPC_INVOKE.PILOT_GET_STATUS),
      checkpointApprove: async (challengeId: string) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.PILOT_CHECKPOINT_APPROVE, challengeId)),
      checkpointReject: async (challengeId: string) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.PILOT_CHECKPOINT_REJECT, challengeId)),
      tidyTabs: (workspaceId?: string) =>
        invoke<PilotTidyResult>(
          IPC_INVOKE.PILOT_TIDY_TABS,
          workspaceId ? { workspaceId } : {}
        ),
      generateBoost: (origin: string, prompt: string) =>
        invoke<PilotBoostResult>(IPC_INVOKE.PILOT_GENERATE_BOOST, { origin, prompt }),
      memoryList: (query?: string) =>
        invoke<MemoryFact[]>(IPC_INVOKE.PILOT_MEMORY_LIST, query ? { query } : {}),
      memoryUpsert: (fact: Partial<MemoryFact> & { key: string; value: string }) =>
        invoke<MemoryFact>(IPC_INVOKE.PILOT_MEMORY_UPSERT, fact),
      memoryDelete: (id: string) => invoke<boolean>(IPC_INVOKE.PILOT_MEMORY_DELETE, id),
    },
    pwa: {
      inspectManifest: (url: string) =>
        invoke<PwaManifestSummary | null>(IPC_INVOKE.PWA_INSPECT_MANIFEST, url),
      installApp: (manifestUrlOrSummary: string | PwaManifestSummary, workspaceId?: string) =>
        invoke<PwaManifestSummary>(IPC_INVOKE.PWA_INSTALL_APP, {
          manifest: manifestUrlOrSummary,
          workspaceId,
        }),
    },
    mods: {
      list: () => invoke<AetherModManifest[]>(IPC_INVOKE.MODS_LIST),
      save: (mod: AetherModManifest) => invoke<AetherModManifest[]>(IPC_INVOKE.MODS_SAVE, mod),
      toggle: (id: string, enabled: boolean) =>
        invoke<AetherModManifest[]>(IPC_INVOKE.MODS_TOGGLE, { id, enabled }),
      remove: (id: string) => invoke<AetherModManifest[]>(IPC_INVOKE.MODS_REMOVE, id),
    },
    on: {
      tabsUpdated: (cb) =>
        subscribe<{ tabs: Tab[]; activeTabId: string | null; activeWorkspaceId?: string }>(
          IPC_EVENTS.TABS_UPDATED,
          cb
        ),
      groupsUpdated: (cb) => subscribe<TabGroup[]>(IPC_EVENTS.GROUPS_UPDATED, cb),
      workspacesUpdated: (cb) =>
        subscribe<{ workspaces: Workspace[]; activeWorkspaceId: string }>(
          IPC_EVENTS.WORKSPACES_UPDATED,
          cb
        ),
      splitViewUpdated: (cb) => subscribe<SplitViewState>(IPC_EVENTS.SPLIT_VIEW_UPDATED, cb),
      windowStateUpdated: (cb) => subscribe<WindowState>(IPC_EVENTS.WINDOW_STATE_UPDATED, cb),
      settingsUpdated: (cb) => subscribe<BrowserSettings>(IPC_EVENTS.SETTINGS_UPDATED, cb),
      metricsUpdated: (cb) => subscribe<SystemMetrics>(IPC_EVENTS.METRICS_UPDATED, cb),
      tabMetricsUpdated: (cb) =>
        subscribe<TabMetricsDeltaMap>(IPC_EVENTS.TAB_METRICS_UPDATED, cb),
      downloadsUpdated: (cb) => subscribe<DownloadItem[]>(IPC_EVENTS.DOWNLOADS_UPDATED, cb),
      shieldStatsUpdated: (cb) => subscribe<ShieldStats>(IPC_EVENTS.SHIELD_STATS_UPDATED, cb),
      shieldBlockedRequest: (cb) =>
        subscribe<BlockedRequestEvent>(IPC_EVENTS.SHIELD_BLOCKED_REQUEST, cb),
      findInPageResult: (cb) => subscribe<FindInPageResult>(IPC_EVENTS.FIND_IN_PAGE_RESULT, cb),
      shortcutTriggered: (cb) =>
        subscribe<string | { id?: string }>(IPC_EVENTS.SHORTCUT_TRIGGERED, (raw) => {
          const id = typeof raw === 'string' ? raw : raw?.id;
          if (typeof id === 'string' && id) {
            cb(id);
          }
        }),
      openCommandPalette: (cb) =>
        subscribe<{ source?: string } | undefined>(IPC_EVENTS.OPEN_COMMAND_PALETTE, cb),
      zapperSelected: (cb) =>
        subscribe<{
          tabId: string;
          origin: string;
          selector: string;
          stopped?: boolean;
          config?: SiteBoostConfig;
        }>(IPC_EVENTS.ZAPPER_SELECTED, cb),
      statusBarText: (cb) =>
        subscribe<{ text: string; tabId?: string }>(IPC_EVENTS.STATUS_BAR_TEXT, cb),
      dismissOverlays: (cb) =>
        subscribe<{ keepPersistent?: boolean } | void>(IPC_EVENTS.DISMISS_OVERLAYS, cb),
      translateState: (cb) => subscribe<TranslateStatePayload>(IPC_EVENTS.TRANSLATE_STATE, cb),
      vaultStatus: (cb) => subscribe<VaultStatus>(IPC_EVENTS.VAULT_STATUS, cb),
      vaultPasswordPrompt: (cb) =>
        subscribe<VaultPasswordPromptPayload | null>(IPC_EVENTS.VAULT_PASSWORD_PROMPT, cb),
      vaultAutofillState: (cb) =>
        subscribe<VaultAutofillStatePayload>(IPC_EVENTS.VAULT_AUTOFILL_STATE, cb),
      vaultCardsUpdated: (cb) =>
        subscribe<VaultCardSummary[]>(IPC_EVENTS.VAULT_CARDS_UPDATED, cb),
      vaultAddressesUpdated: (cb) =>
        subscribe<VaultAddress[]>(IPC_EVENTS.VAULT_ADDRESSES_UPDATED, cb),
      inlineAutofillRequested: (cb) =>
        subscribe<InlineAutofillRequest>(IPC_EVENTS.INLINE_AUTOFILL_REQUESTED, cb),
      extensionsUpdated: (cb) =>
        subscribe<ExtensionsManifest>(IPC_EVENTS.EXTENSIONS_UPDATED, cb),
      profilesUpdated: (cb) => subscribe<ProfilesManifest>(IPC_EVENTS.PROFILES_UPDATED, cb),
      sidebarUpdated: (cb) => subscribe<SidebarAppState>(IPC_EVENTS.SIDEBAR_UPDATED, cb),
      permissionPrompt: (cb) =>
        subscribe<PermissionPromptPayload>(IPC_EVENTS.PERMISSION_PROMPT, cb),
      appUpdateState: (cb) =>
        subscribe<AppUpdateState>(IPC_EVENTS.APP_UPDATE_STATE, cb),
      tunnelStatusChanged: (cb) =>
        subscribe<TunnelStatus>(IPC_EVENTS.TUNNEL_STATUS_CHANGED, cb),
      tabDropPreview: (cb) =>
        subscribe<{ active: boolean; ratio?: number }>(IPC_EVENTS.TAB_DROP_PREVIEW, cb),
      tabUnresponsive: (cb) =>
        subscribe<{ tabId: string; unresponsive?: boolean }>(IPC_EVENTS.TAB_UNRESPONSIVE, cb),
      aiStreamChunk: (cb) => subscribe<AiStreamChunkPayload>(IPC_EVENTS.AI_STREAM_CHUNK, cb),
      aiStreamDone: (cb) => subscribe<AiStreamDonePayload>(IPC_EVENTS.AI_STREAM_DONE, cb),
      syncStatusUpdated: (cb) => subscribe<SyncStatus>(IPC_EVENTS.SYNC_STATUS_UPDATED, cb),
      glanceUpdated: (cb) => subscribe<GlanceState>(IPC_EVENTS.GLANCE_UPDATED, cb),
      foldersUpdated: (cb) => subscribe<TabFolder[]>(IPC_EVENTS.FOLDERS_UPDATED, cb),
      modsUpdated: (cb) => subscribe<AetherModManifest[]>(IPC_EVENTS.MODS_UPDATED, cb),
      pilotCheckpoint: (cb) =>
        subscribe<CheckpointChallenge | null>('event:pilot-checkpoint', cb),
      pilotStatusUpdated: (cb) => subscribe<PilotStatus>(IPC_EVENTS.PILOT_STATUS_UPDATED, cb),
      pwaAppsUpdated: (cb) => subscribe<PwaManifestSummary[]>(IPC_EVENTS.PWA_APPS_UPDATED, cb),
      spaceRouted: (cb) => subscribe<SpaceRouteEventPayload>(IPC_EVENTS.SPACE_ROUTED, cb),
      spaceRoutePrompt: (cb) =>
        subscribe<SpaceRouteEventPayload>(IPC_EVENTS.SPACE_ROUTE_PROMPT, cb),
    },
  };
}
