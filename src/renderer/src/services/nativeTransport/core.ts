/// <reference types="vite/client" />
import { IPC_INVOKE } from '@shared/ipc';
import {
  asNumber,
  asOptionalString,
  extractIpcErrorMessage,
  isBoolean,
  isRecord,
  isString,
  validateIpcEnvelope,
} from '@shared/ipcValidation';
import type { ScreenshotMode, ScreenshotResult } from '@shared/types';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { registerNativeClipboardBridge } from '../../utils/clipboard';
import { hasUnsafeUrlScheme } from '../../utils/format';

const RPC_TIMEOUT_DEFAULT_MS = 30_000;
const RPC_TIMEOUT_LONG_MS = 120_000;
const RPC_TIMEOUT_PILOT_MS = 300_000;

export function getChannelTimeoutMs(channel: string): number {
  if (channel === IPC_INVOKE.PILOT_RUN_START) {
    return RPC_TIMEOUT_PILOT_MS;
  }
  if (
    channel === IPC_INVOKE.DIALOG_PICK_FOLDER ||
    channel.startsWith('dialog:') ||
    channel === IPC_INVOKE.SYNC_BYOC_PICK_FOLDER ||
    channel === IPC_INVOKE.EXTENSIONS_INSTALL_UNPACKED ||
    channel === IPC_INVOKE.EXTENSIONS_INSTALL_ARCHIVE ||
    channel === IPC_INVOKE.SYNC_EXPORT_BUNDLE ||
    channel === IPC_INVOKE.SYNC_IMPORT_BUNDLE ||
    channel === IPC_INVOKE.VAULT_UNLOCK_HELLO ||
    channel === IPC_INVOKE.VAULT_HELLO_ENABLE ||
    channel === IPC_INVOKE.WORKSPACE_UNLOCK ||
    channel === IPC_INVOKE.FOLDERS_REFRESH_LIVE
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
    channel === IPC_INVOKE.SYNC_CREATE_PAIRING ||
    channel === IPC_INVOKE.SYNC_JOIN_PAIRING ||
    channel === IPC_INVOKE.SYNC_SEND_TAB ||
    channel === IPC_INVOKE.SYNC_POLL_SENT_TABS ||
    channel === IPC_INVOKE.PILOT_TIDY_TABS ||
    channel === IPC_INVOKE.PILOT_GENERATE_BOOST ||
    channel === IPC_INVOKE.VOICE_MODEL_DOWNLOAD ||
    channel === IPC_INVOKE.VOICE_START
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

export const AETHER_CHROME_STORAGE_PREFIX = 'aether.';

export type StorageSnapshotReader = Pick<Storage, 'length' | 'key' | 'getItem'>;
export type StorageSnapshotWriter = Pick<Storage, 'setItem'>;
export type StorageSnapshotTarget = StorageSnapshotReader & StorageSnapshotWriter;

export interface NativeInvokeOptions {
  signal?: AbortSignal;
}

export type NativeInvokeFn = <T>(channel: string, ...args: unknown[]) => Promise<T>;
export type NativeInvokeWithOptionsFn = <T>(
  channel: string,
  args: unknown[],
  options?: NativeInvokeOptions
) => Promise<T>;
export type NativeSubscribeFn = <T>(channel: string, cb: (payload: T) => void) => () => void;

export interface NativeTransportContext {
  invoke: NativeInvokeFn;
  invokeWithOptions: NativeInvokeWithOptionsFn;
  subscribe: NativeSubscribeFn;
}

export function logTransportDebug(scope: string, err: unknown): void {
  logIgnoredError(`nativeTransport.${scope}`, err);
}

function getDefaultLocalStorage(): StorageSnapshotTarget | undefined {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : undefined;
  } catch (err) {
    logTransportDebug('localStorage.access', err);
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
      if (isString(key) && isAetherChromeStorageKey(key)) {
        const value = storage.getItem(key);
        if (value !== null) {
          snapshot[key] = value;
        }
      }
    }
  } catch (err) {
    logTransportDebug('localStorage.snapshot', err);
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
    } catch (err) {
      logTransportDebug('localStorage.restore', err);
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
  if (isBoolean(raw)) return { ok: raw };
  if (isRecord(raw) && 'ok' in raw) {
    return { ok: Boolean(raw.ok) };
  }
  return { ok: Boolean(raw) };
}

export function normalizePdfResult(raw: unknown): { ok: boolean; path: string | null } {
  if (isString(raw)) {
    return { ok: raw.length > 0, path: raw || null };
  }
  if (isRecord(raw)) {
    const path = asOptionalString(raw.path) ?? null;
    return { ok: Boolean(raw.ok ?? path), path };
  }
  return { ok: false, path: null };
}

export function normalizeContextActionResult(
  raw: unknown
): { ok: boolean; path?: string } {
  if (isBoolean(raw)) return { ok: raw };
  if (isRecord(raw)) {
    return {
      ok: Boolean(raw.ok),
      path: asOptionalString(raw.path),
    };
  }
  return { ok: false };
}

export function normalizeScreenshotResult(
  raw: Partial<ScreenshotResult> | null | undefined,
  fallbackMode: ScreenshotMode = 'visible'
): ScreenshotResult | null {
  if (!isRecord(raw) || (!raw.savedPath && !raw.dataUrl)) return null;
  return {
    ok: raw.ok ?? true,
    mode: raw.mode ?? fallbackMode,
    dataUrl: raw.dataUrl ?? '',
    width: asNumber(raw.width, 0),
    height: asNumber(raw.height, 0),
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
  } catch (err) {
    logTransportDebug('url.stripTrackingParams', err);
    return rawUrl;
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

export function createNativeTransportContext(
  ipc: { postMessage: (message: string) => void },
  targetWindow: NativeIpcWindow
): NativeTransportContext {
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
      cleanupAbort?: () => void;
    }
  >();
  const eventListeners = new Map<string, Set<(payload: unknown) => void>>();

  const createAbortError = (signal: AbortSignal): Error => {
    const reason: unknown = signal.reason;
    if (reason instanceof Error) return reason;
    if (typeof DOMException !== 'undefined') {
      return new DOMException('IPC request aborted', 'AbortError');
    }
    const err = new Error('IPC request aborted');
    err.name = 'AbortError';
    return err;
  };

  const disposePending = () => {
    for (const [id, entry] of pending.entries()) {
      pending.delete(id);
      if (entry.timer !== undefined) {
        clearTimeout(entry.timer);
      }
      entry.cleanupAbort?.();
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
    entry.cleanupAbort?.();
    if (ok) {
      entry.resolve(payload);
    } else {
      entry.reject(new Error(extractIpcErrorMessage(payload)));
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
      if (isString(rawData)) {
        try {
          rawData = JSON.parse(rawData);
        } catch (err) {
          logTransportDebug('webview.message.parse', err);
          return;
        }
      }
      const msg = validateIpcEnvelope(rawData);
      if (!msg) return;
      if (msg.t === 'res') {
        resolveResponse(msg.id, msg.ok, msg.p);
      } else {
        emitEvent(msg.ch, msg.p);
      }
    };

    webview.addEventListener('message', handleWebViewMessage);
    attachedWebViewListeners.set(targetWindow as object, {
      webview,
      listener: handleWebViewMessage,
    });
  }

  function invokeWithOptions<T>(
    channel: string,
    args: unknown[],
    options?: NativeInvokeOptions
  ): Promise<T> {
    const signal = options?.signal;
    if (signal?.aborted) {
      return Promise.reject(createAbortError(signal));
    }
    const id = `rpc_${clientNonce}_${++reqSeq}`;
    const timeoutMs = getChannelTimeoutMs(channel);
    return new Promise<T>((resolve, reject) => {
      let cleanupAbort: (() => void) | undefined;
      const timer =
        timeoutMs > 0
          ? setTimeout(() => {
              pending.delete(id);
              cleanupAbort?.();
              reject(new Error(`IPC timeout on ${channel}`));
            }, timeoutMs)
          : undefined;

      if (signal) {
        const onAbort = () => {
          const entry = pending.get(id);
          if (!entry) return;
          pending.delete(id);
          if (entry.timer !== undefined) {
            clearTimeout(entry.timer);
          }
          cleanupAbort?.();
          reject(createAbortError(signal));
        };
        signal.addEventListener('abort', onAbort, { once: true });
        cleanupAbort = () => {
          signal.removeEventListener('abort', onAbort);
        };
      }

      pending.set(id, {
        resolve: resolve as (v: unknown) => void,
        reject,
        timer,
        cleanupAbort,
      });

      try {
        ipc.postMessage(JSON.stringify({ id, channel, args }));
      } catch (err) {
        pending.delete(id);
        if (timer !== undefined) clearTimeout(timer);
        cleanupAbort?.();
        reject(err instanceof Error ? err : new Error(String(err)));
      }
    });
  }

  function invoke<T>(channel: string, ...args: unknown[]): Promise<T> {
    return invokeWithOptions<T>(channel, args);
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

  return { invoke, invokeWithOptions, subscribe };
}
