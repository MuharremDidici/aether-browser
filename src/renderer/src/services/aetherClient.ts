import { IPC_INVOKE, type AetherAPI } from '@shared/ipc';
import type {
  BrowserSettings,
  ClosedTabEntry,
  CustomSearchEngine,
  FilterListInfo,
  FilterListsStatus,
  ImportOptions,
  ImportResult,
  PageContextMenuPayload,
  ReadingListItem,
  ScreenshotClip,
  ScreenshotMode,
  ScreenshotResult,
  SessionSnapshot,
  SiteBoostConfig,
  TranslateStatePayload,
  UserAgentPreset,
} from '@shared/types';
import type {
  ClearBrowsingDataOptions,
  FolderPickResult,
  ForgetfulDomainToggleResult,
  PermissionPromptPayload,
  PermissionPromptResponsePayload,
  VaultBreachReport,
} from '@shared/security-types';
import {
  DEFAULT_BOOST_CONFIG,
  compileBoostCss,
  isBoostActive,
  normalizeBoostConfig,
} from './boostUtils';
import {
  createNativeRustAPI,
  getNativeInvokeRef,
  isNativeRustBridgeAvailable,
  normalizeContextActionResult,
  normalizeOkResult,
  normalizePdfResult,
  normalizeScreenshotResult,
  rangeToMs,
  resetNativeTransportRefs,
  stripTrackingParamsLocal,
  type NativeIpcWindow,
  type WebViewHostBridge,
  type WebViewMessageListenerEvent,
  type WebViewPostMessageEnvelope,
} from './nativeTransport';
import { createPreviewFallbackAPI } from './previewFallback';

export type {
  CustomSearchEngine,
  FilterListInfo,
  FilterListsStatus,
  FolderPickResult,
  ForgetfulDomainToggleResult,
  ImportOptions,
  ImportResult,
  NativeIpcWindow,
  PageContextMenuPayload,
  PermissionPromptPayload,
  PermissionPromptResponsePayload,
  ReadingListItem,
  ScreenshotClip,
  ScreenshotMode,
  ScreenshotResult,
  SessionSnapshot,
  SiteBoostConfig,
  TranslateStatePayload,
  UserAgentPreset,
  VaultBreachReport,
  WebViewHostBridge,
  WebViewMessageListenerEvent,
  WebViewPostMessageEnvelope,
};

export type ExtendedBrowserSettings = BrowserSettings;

export {
  DEFAULT_BOOST_CONFIG,
  compileBoostCss,
  createNativeRustAPI,
  createPreviewFallbackAPI,
  isBoostActive,
  isNativeRustBridgeAvailable,
  normalizeBoostConfig,
  normalizeContextActionResult,
  normalizeOkResult,
  normalizePdfResult,
  normalizeScreenshotResult,
  rangeToMs,
  stripTrackingParamsLocal,
};

let cachedClient: AetherAPI | null = null;

/**
 * Returns the active AetherAPI transport:
 * 1. Native Rust WebView2 (`window.ipc.postMessage` + `window.chrome.webview` `message` / `window.__aetherResolve`)
 * 2. Standalone browser / unit-test preview fallback
 */
export function getAetherAPI(): AetherAPI {
  if (cachedClient) return cachedClient;
  if (typeof window !== 'undefined') {
    const win = window as unknown as NativeIpcWindow;
    if (typeof win.ipc?.postMessage === 'function') {
      cachedClient = createNativeRustAPI(win.ipc, win);
      return cachedClient;
    }
  }
  cachedClient = createPreviewFallbackAPI();
  return cachedClient;
}

/** Resets cached singleton (used in Vitest unit tests). */
export function resetAetherAPICache(): void {
  cachedClient = null;
  resetNativeTransportRefs();
}

/**
 * Initiates native OS window drag on the frameless titlebar (wry / Windows).
 */
export function startWindowDrag(): void {
  getAetherAPI().window.startDrag();
}

/**
 * Backwards-compatible facade delegating to the unified `AetherAPI`
 * so existing Wave 1 components continue to compile and benefit from normalized IPC results.
 */
export const aetherExtras = {
  async reorderTabs(fromId: string, toId: string, placeAfter = false): Promise<void> {
    await getAetherAPI().tabs.reorder(fromId, toId, placeAfter);
  },
  async getClosedTabs(): Promise<ClosedTabEntry[]> {
    return getAetherAPI().tabs.getClosed();
  },
  async pip(tabId: string): Promise<{ ok: boolean }> {
    return getAetherAPI().tabs.togglePip(tabId);
  },
  async savePdf(tabId: string): Promise<{ ok: boolean; path?: string }> {
    const res = await getAetherAPI().tabs.printToPdf(tabId);
    return { ok: res.ok, path: res.path ?? undefined };
  },
  async translate(tabId: string, targetLang: string): Promise<void> {
    getAetherAPI();
    const invoke = getNativeInvokeRef();
    if (invoke) {
      await invoke<void>(IPC_INVOKE.TAB_TRANSLATE, tabId, targetLang);
      return;
    }
    await getAetherAPI().tabs.translateInPlace(tabId, targetLang);
  },
  async clearBrowsingData(options?: ClearBrowsingDataOptions): Promise<void> {
    await getAetherAPI().security.clearBrowsingData(options ?? {});
  },
  readingList: {
    list: () => getAetherAPI().readingList.list(),
    add: (item: { url: string; title: string; favicon?: string }) =>
      getAetherAPI().readingList.add(item),
    toggleRead: (id: string) => getAetherAPI().readingList.toggleRead(id),
    delete: (id: string) => getAetherAPI().readingList.delete(id),
  },
  notes: {
    get: () => getAetherAPI().notes.get(),
    save: (text: string) => getAetherAPI().notes.save(text),
  },
  onStatusBarText: (cb: (payload: { text: string }) => void) =>
    getAetherAPI().on.statusBarText(cb),
  onOverlayBackdrop: (cb: (payload: { dataUrl: string | null }) => void) =>
    getAetherAPI().on.overlayBackdrop(cb),
  translateInPlace: (tabId: string, targetLang: string) =>
    getAetherAPI().tabs.translateInPlace(tabId, targetLang),
  translateRestore: (tabId: string) => getAetherAPI().tabs.translateRestore(tabId),
  async translateText(
    text: string,
    targetLang: string
  ): Promise<{ ok?: boolean; translatedText?: string }> {
    getAetherAPI();
    const invoke = getNativeInvokeRef();
    if (invoke) {
      return await invoke<{ ok?: boolean; translatedText?: string }>(
        IPC_INVOKE.TRANSLATE_TEXT,
        { text, targetLang }
      );
    }
    return { ok: true, translatedText: text };
  },
  async pageContextAction(
    tabId: string,
    action: string,
    payload?: string
  ): Promise<{ ok: boolean; path?: string }> {
    getAetherAPI();
    const invoke = getNativeInvokeRef();
    if (invoke) {
      const raw = await invoke<unknown>(IPC_INVOKE.TAB_CONTEXT_ACTION, {
        tabId,
        action,
        payload,
      });
      return normalizeContextActionResult(raw);
    }
    if (action === 'copy-text' && payload && typeof navigator !== 'undefined') {
      if (!navigator.clipboard?.writeText) return { ok: false };
      try {
        await navigator.clipboard.writeText(payload);
        return { ok: true };
      } catch {
        return { ok: false };
      }
    }
    return { ok: false };
  },
  onTranslateState: (cb: (payload: TranslateStatePayload) => void) =>
    getAetherAPI().on.translateState(cb),
  onPageContextMenu: (cb: (payload: PageContextMenuPayload) => void) =>
    getAetherAPI().on.pageContextMenu(cb),
  applyBoost: (tabId: string, css: string) => getAetherAPI().boosts.apply(tabId, css),
  listBoosts: () => getAetherAPI().boosts.list(),
  saveBoost: (origin: string, config: SiteBoostConfig) =>
    getAetherAPI().boosts.save(origin, config),
  deleteBoost: (origin: string) => getAetherAPI().boosts.delete(origin),
  copyCleanUrl: (tabId: string, fallbackUrl: string) =>
    getAetherAPI().tabs.copyCleanUrl(tabId, fallbackUrl),
  getFilterLists: () => getAetherAPI().security.getFilterLists(),
  updateFilterLists: () => getAetherAPI().security.updateFilterLists(),
  listSessions: () => getAetherAPI().sessions.list(),
  saveSession: (name: string, fallbackTabs?: Array<{ url: string; title: string }>) =>
    getAetherAPI().sessions.save(name, fallbackTabs),
  restoreSession: (id: string) => getAetherAPI().sessions.restore(id),
  deleteSession: (id: string) => getAetherAPI().sessions.delete(id),
};
