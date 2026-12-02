import { IPC_EVENTS, IPC_INVOKE, type AetherAPI, type CreateTabOptions } from '@shared/ipc';
import {
  DEFAULT_SETTINGS,
  DEFAULT_SHIELD_CONFIG,
  DEFAULT_WORKSPACES,
  ECO_MODE_PRESETS,
  INTERNAL_NEW_TAB_URL,
} from '@shared/constants';
import type {
  AiChatMessage,
  AiChatResponse,
  Bookmark,
  BrowserSettings,
  BrowserSnapshot,
  ChromeLayoutInsets,
  ClosedTabEntry,
  CustomSearchEngine,
  DetectedBrowser,
  DownloadItem,
  EcoMode,
  EcoPolicy,
  FilterListInfo,
  FilterListsStatus,
  FindInPageResult,
  HistoryEntry,
  ImportResult,
  MediaSessionInfo,
  OmniboxSuggestion,
  OverlayCutoutRect,
  PageContextMenuPayload,
  ReaderModeContent,
  ReadingListItem,
  ResourceLimiterConfig,
  ScreenshotResult,
  SessionSnapshot,
  SiteBoostConfig,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabGroup,
  TabGroupColor,
  TranslateStatePayload,
  UserAgentPreset,
  WindowState,
  Workspace,
} from '@shared/types';
import type {
  BlockedRequestEvent,
  ClearBrowsingDataOptions,
  PasswordGenOptions,
  PermissionDecision,
  PermissionType,
  SecurityAuditSummary,
  ShieldConfig,
  ShieldStats,
  SitePermissionRecord,
  SiteSecurityInfo,
  SiteShieldOverride,
  TotpCode,
  VaultAutofillStatePayload,
  VaultCommitPromptResult,
  VaultEntry,
  VaultEntrySummary,
  VaultHealthReport,
  VaultPasswordPromptPayload,
  VaultStatus,
} from '@shared/security-types';

export type {
  CustomSearchEngine,
  FilterListInfo,
  FilterListsStatus,
  PageContextMenuPayload,
  ReadingListItem,
  SessionSnapshot,
  SiteBoostConfig,
  TranslateStatePayload,
  UserAgentPreset,
};

export type ExtendedBrowserSettings = BrowserSettings;

interface NativeIpcWindow {
  ipc?: {
    postMessage: (message: string) => void;
  };
  __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
  __aetherEmit?: (channel: string, payload: unknown) => void;
}

const RPC_TIMEOUT_MS = 30_000;

export const DEFAULT_BOOST_CONFIG: SiteBoostConfig = {
  enabled: true,
  forceDark: false,
  fontScale: 100,
  sepiaTint: false,
  grayscale: false,
  hideImages: false,
  readerTint: 'none',
  customCss: '',
};

export function compileBoostCss(cfg: SiteBoostConfig): string {
  if (cfg.enabled === false) return '';
  const rules: string[] = [];
  const filters: string[] = [];
  if (cfg.forceDark) filters.push('invert(0.92) hue-rotate(180deg)');
  if (cfg.sepiaTint || cfg.readerTint === 'sepia') filters.push('sepia(0.28) contrast(0.96)');
  if (cfg.grayscale || cfg.readerTint === 'grayscale') filters.push('grayscale(1)');
  if (filters.length > 0) {
    rules.push(`html { filter: ${filters.join(' ')} !important; }`);
  }
  if (cfg.forceDark) {
    rules.push(
      `img, video, picture, canvas, svg, [style*="background-image"] { filter: invert(1) hue-rotate(180deg) !important; }`
    );
  }
  if (cfg.fontScale && cfg.fontScale !== 100 && cfg.fontScale !== 1) {
    const pct = cfg.fontScale <= 4 ? Math.round(cfg.fontScale * 100) : cfg.fontScale;
    if (pct !== 100) {
      rules.push(`html { font-size: ${pct}% !important; }`);
    }
  }
  if (cfg.hideImages) {
    rules.push(`img, picture, svg, video { opacity: 0.04 !important; }`);
  }
  if (cfg.customCss && cfg.customCss.trim()) {
    rules.push(cfg.customCss.trim());
  }
  return rules.join('\n');
}

export function isBoostActive(cfg?: SiteBoostConfig | null): boolean {
  if (!cfg || cfg.enabled === false) return false;
  return (
    cfg.forceDark ||
    cfg.fontScale !== 100 ||
    cfg.sepiaTint ||
    cfg.grayscale ||
    cfg.hideImages ||
    Boolean(cfg.customCss && cfg.customCss.trim().length > 0)
  );
}

export function normalizeBoostConfig(
  origin: string,
  raw?: Partial<SiteBoostConfig> | null
): SiteBoostConfig {
  const { css: legacyCss, ...rest } = raw ?? {};
  const customCss =
    typeof rest.customCss === 'string' && rest.customCss.length > 0
      ? rest.customCss
      : typeof legacyCss === 'string'
        ? legacyCss
        : '';
  const sepiaTint = Boolean(rest.sepiaTint ?? rest.readerTint === 'sepia');
  const grayscale = Boolean(rest.grayscale ?? rest.readerTint === 'grayscale');
  const readerTint =
    rest.readerTint ?? (sepiaTint ? 'sepia' : grayscale ? 'grayscale' : 'none');

  return {
    ...DEFAULT_BOOST_CONFIG,
    ...rest,
    host: rest.host || origin,
    enabled: rest.enabled ?? true,
    sepiaTint,
    grayscale,
    hideImages: Boolean(rest.hideImages),
    readerTint,
    customCss,
  };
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

export function stripTrackingParamsLocal(rawUrl: string): string {
  try {
    const u = new URL(rawUrl);
    const stripKeys = [
      'utm_source',
      'utm_medium',
      'utm_campaign',
      'utm_term',
      'utm_content',
      'fbclid',
      'gclid',
      'dclid',
      'msclkid',
      'mc_cid',
      'mc_eid',
      'igshid',
      'si',
      'ref_src',
      'ref_url',
    ];
    for (const k of stripKeys) u.searchParams.delete(k);
    return u.toString();
  } catch {
    return rawUrl;
  }
}

const BOOSTS_STORAGE_KEY = 'aether.siteBoosts';
const SESSIONS_STORAGE_KEY = 'aether.savedSessions';
const READING_LIST_KEY = 'aether.readingList';
const NOTES_KEY = 'aether.quickNotes';

function readStorageJson<T>(key: string, fallback: T): T {
  try {
    if (typeof localStorage === 'undefined') return fallback;
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

function writeStorageJson(key: string, value: unknown): void {
  try {
    if (typeof localStorage === 'undefined') return;
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // ignore storage quota errors
  }
}

let nativeInvokeRef: (<T>(channel: string, ...args: unknown[]) => Promise<T>) | null = null;
let nativeSubscribeRef: (<T>(channel: string, cb: (payload: T) => void) => () => void) | null = null;

/**
 * Native Rust + WebView2 (wry) JSON-RPC bridge implementing the full `AetherAPI`.
 * - Outgoing invokes: `window.ipc.postMessage(JSON.stringify({ id, channel, args }))`
 * - Incoming responses: `window.__aetherResolve(id, ok, payload)`
 * - Incoming push events: `window.__aetherEmit(channel, payload)`
 */
export function createNativeRustAPI(
  ipc: { postMessage: (message: string) => void },
  targetWindow: NativeIpcWindow = window as unknown as NativeIpcWindow
): AetherAPI {
  let reqSeq = 0;
  const pending = new Map<
    string,
    {
      resolve: (value: unknown) => void;
      reject: (reason: Error) => void;
      timer: ReturnType<typeof setTimeout>;
    }
  >();
  const eventListeners = new Map<string, Set<(payload: unknown) => void>>();

  targetWindow.__aetherResolve = (id: string, ok: boolean, payload: unknown) => {
    const entry = pending.get(id);
    if (!entry) return;
    pending.delete(id);
    clearTimeout(entry.timer);
    if (ok) {
      entry.resolve(payload);
    } else {
      const msg =
        typeof payload === 'string'
          ? payload
          : payload && typeof payload === 'object' && 'message' in payload
            ? String((payload as { message: unknown }).message)
            : JSON.stringify(payload);
      entry.reject(new Error(msg || 'Native IPC error'));
    }
  };

  targetWindow.__aetherEmit = (channel: string, payload: unknown) => {
    const set = eventListeners.get(channel);
    if (!set || set.size === 0) return;
    for (const cb of set) {
      try {
        cb(payload);
      } catch {
        // isolate listener exceptions
      }
    }
  };

  function invoke<T>(channel: string, ...args: unknown[]): Promise<T> {
    const id = `rpc_${++reqSeq}`;
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`IPC timeout on ${channel}`));
      }, RPC_TIMEOUT_MS);

      pending.set(id, {
        resolve: resolve as (v: unknown) => void,
        reject,
        timer,
      });

      try {
        ipc.postMessage(JSON.stringify({ id, channel, args }));
      } catch (err) {
        pending.delete(id);
        clearTimeout(timer);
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
      set?.delete(wrapped);
    };
  }

  nativeInvokeRef = invoke;
  nativeSubscribeRef = subscribe;

  return {
    app: {
      getSnapshot: () => invoke<BrowserSnapshot>(IPC_INVOKE.APP_GET_SNAPSHOT),
    },
    window: {
      startDrag: () => {
        try {
          ipc.postMessage(
            JSON.stringify({ id: `drag_${Date.now()}`, channel: IPC_INVOKE.WINDOW_START_DRAG, args: [] })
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
      setOverlayCutouts: (rects: OverlayCutoutRect[], interactive: boolean) =>
        invoke<void>(IPC_INVOKE.WINDOW_SET_OVERLAY_CUTOUTS, { rects, interactive }),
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
      reorder: (tabId: string, toIndexOrId: number | string) =>
        invoke<void>(IPC_INVOKE.TAB_REORDER, tabId, toIndexOrId),
      navigate: (tabId: string, input: string) =>
        invoke<void>(IPC_INVOKE.TAB_NAVIGATE, tabId, input),
      goBack: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_GO_BACK, tabId),
      goForward: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_GO_FORWARD, tabId),
      reload: (tabId: string, ignoreCache?: boolean) =>
        invoke<void>(IPC_INVOKE.TAB_RELOAD, tabId, ignoreCache),
      stop: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_STOP, tabId),
      setZoom: (tabId: string, factor: number) =>
        invoke<number>(IPC_INVOKE.TAB_SET_ZOOM, tabId, factor),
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
      captureScreenshot: async (tabId: string, mode?: 'visible' | 'full' | 'region') => {
        const channel = mode ? IPC_INVOKE.SCREENSHOT_CAPTURE : IPC_INVOKE.TAB_CAPTURE_SCREENSHOT;
        const raw = await invoke<Partial<ScreenshotResult> | null>(
          channel,
          mode ? { tabId, mode } : tabId
        );
        if (!raw || !raw.savedPath) return null;
        return {
          ok: raw.ok ?? true,
          savedPath: raw.savedPath,
          dataUrl: raw.dataUrl ?? '',
          mode: raw.mode ?? mode ?? 'visible',
          width: raw.width,
          height: raw.height,
        };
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
        return normalizeOkResult(raw);
      },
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
      copyCleanUrl: async (tabId: string, fallbackUrl = '') => {
        try {
          const res = await invoke<string | { ok?: boolean; url?: string }>(
            IPC_INVOKE.TAB_COPY_CLEAN_URL,
            { tabId }
          );
          if (typeof res === 'string' && res) return res;
          if (res && typeof res === 'object' && res.url) return res.url;
        } catch {
          // fallback below
        }
        const clean = stripTrackingParamsLocal(fallbackUrl);
        if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(clean).catch(() => {});
        }
        return clean;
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
        strictIsolation?: boolean
      ) =>
        invoke<Workspace>(
          IPC_INVOKE.WORKSPACE_CREATE,
          name,
          icon,
          color,
          isPrivate,
          strictIsolation
        ),
      switch: (workspaceId: string) => invoke<void>(IPC_INVOKE.WORKSPACE_SWITCH, workspaceId),
      update: (
        workspaceId: string,
        patch: Partial<Pick<Workspace, 'name' | 'icon' | 'color' | 'strictIsolation'>>
      ) => invoke<Workspace | null>(IPC_INVOKE.WORKSPACE_UPDATE, workspaceId, patch),
      delete: (workspaceId: string) => invoke<void>(IPC_INVOKE.WORKSPACE_DELETE, workspaceId),
    },
    splitView: {
      enable: (leftTabId?: string, rightTabId?: string) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_ENABLE, leftTabId, rightTabId),
      disable: () => invoke<SplitViewState>(IPC_INVOKE.SPLIT_DISABLE),
      setRatio: (ratio: number) => invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_RATIO, ratio),
      swap: () => invoke<SplitViewState>(IPC_INVOKE.SPLIT_SWAP),
      setActivePane: (pane: 'left' | 'right') =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_ACTIVE_PANE, pane),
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
      isBookmarked: (url: string) => invoke<boolean>(IPC_INVOKE.BOOKMARKS_IS_BOOKMARKED, url),
      exportHtml: () => invoke<string>(IPC_INVOKE.BOOKMARKS_EXPORT_HTML),
      importHtml: (html: string) => invoke<number>(IPC_INVOKE.BOOKMARKS_IMPORT_HTML, html),
    },
    history: {
      query: (search?: string, limit?: number, workspaceId?: string | null) =>
        invoke<HistoryEntry[]>(IPC_INVOKE.HISTORY_QUERY, search, limit, workspaceId ?? undefined),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.HISTORY_DELETE, id),
      clear: (range?: 'hour' | 'day' | 'week' | 'all', workspaceId?: string | null) =>
        invoke<void>(IPC_INVOKE.HISTORY_CLEAR, range, workspaceId ?? undefined),
    },
    downloads: {
      list: () => invoke<DownloadItem[]>(IPC_INVOKE.DOWNLOADS_LIST),
      pause: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_PAUSE, id),
      resume: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_RESUME, id),
      cancel: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_CANCEL, id),
      open: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_OPEN, id),
      showInFolder: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_SHOW_IN_FOLDER, id),
      clearCompleted: () => invoke<void>(IPC_INVOKE.DOWNLOADS_CLEAR_COMPLETED),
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
    },
    security: {
      getShieldConfig: () => invoke<ShieldConfig>(IPC_INVOKE.SECURITY_GET_SHIELD_CONFIG),
      updateShieldConfig: (patch: Partial<ShieldConfig>) =>
        invoke<ShieldConfig>(IPC_INVOKE.SECURITY_UPDATE_SHIELD_CONFIG, patch),
      setSiteOverride: (host: string, override: Partial<SiteShieldOverride> | null) =>
        invoke<ShieldConfig>(IPC_INVOKE.SECURITY_SET_SITE_OVERRIDE, host, override),
      toggleWhitelist: (origin: string) =>
        invoke<boolean>(IPC_INVOKE.SECURITY_TOGGLE_WHITELIST, origin),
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
      clearPermissions: (origin?: string) =>
        invoke<void>(IPC_INVOKE.SECURITY_CLEAR_PERMISSIONS, origin),
      clearBrowsingData: async (options: ClearBrowsingDataOptions) => {
        const normalized: ClearBrowsingDataOptions = {
          ...options,
          localStorage: options.localStorage ?? options.storage ?? false,
          rangeMs: options.rangeMs !== undefined ? options.rangeMs : rangeToMs(options.range),
        };
        await invoke<unknown>(IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA, normalized);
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
    },
    vault: {
      getStatus: () => invoke<VaultStatus>(IPC_INVOKE.VAULT_GET_STATUS),
      setup: (masterPassword: string) => invoke<boolean>(IPC_INVOKE.VAULT_SETUP, masterPassword),
      unlock: (masterPassword: string) => invoke<boolean>(IPC_INVOKE.VAULT_UNLOCK, masterPassword),
      lock: () => invoke<void>(IPC_INVOKE.VAULT_LOCK),
      list: (origin?: string) => invoke<VaultEntrySummary[]>(IPC_INVOKE.VAULT_LIST, origin),
      get: (id: string) => invoke<VaultEntry | null>(IPC_INVOKE.VAULT_GET, id),
      save: (entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string }) =>
        invoke<VaultEntrySummary>(IPC_INVOKE.VAULT_SAVE, entry),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_DELETE, id),
      generatePassword: (length?: number, options?: PasswordGenOptions) =>
        invoke<string>(IPC_INVOKE.VAULT_GENERATE_PASSWORD, length, options),
      getTotp: (id: string) => invoke<TotpCode | null>(IPC_INVOKE.VAULT_TOTP, id),
      getHealth: () => invoke<VaultHealthReport>(IPC_INVOKE.VAULT_HEALTH),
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
        const local = readStorageJson<Record<string, SiteBoostConfig>>(BOOSTS_STORAGE_KEY, {});
        local[origin] = normalized;
        writeStorageJson(BOOSTS_STORAGE_KEY, local);
        try {
          await invoke<void>(IPC_INVOKE.BOOSTS_SAVE, { origin, config: normalized });
        } catch (err) {
          console.error('[aetherClient] boosts.save failed:', err);
          throw err;
        }
      },
      delete: async (origin: string) => {
        const local = readStorageJson<Record<string, SiteBoostConfig>>(BOOSTS_STORAGE_KEY, {});
        delete local[origin];
        writeStorageJson(BOOSTS_STORAGE_KEY, local);
        try {
          await invoke<void>(IPC_INVOKE.BOOSTS_DELETE, origin);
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
      save: async (name) => invoke<SessionSnapshot | null>(IPC_INVOKE.SESSIONS_SAVE, name),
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
      run: (options) => invoke<ImportResult>(IPC_INVOKE.IMPORTER_RUN, options),
    },
    media: {
      list: () => invoke<MediaSessionInfo[]>(IPC_INVOKE.MEDIA_LIST),
      control: async (tabId, action) => {
        const raw = await invoke<unknown>(IPC_INVOKE.MEDIA_CONTROL, { tabId, action });
        return normalizeOkResult(raw);
      },
    },
    ai: {
      chat: (messages: AiChatMessage[], options?: { tabId?: string; includePageContext?: boolean }) =>
        invoke<AiChatResponse>(IPC_INVOKE.AI_CHAT, { messages, ...(options ?? {}) }),
      summarizeTab: (tabId: string, language?: string) =>
        invoke<AiChatResponse>(IPC_INVOKE.AI_SUMMARIZE_TAB, { tabId, language }),
    },
    on: {
      tabsUpdated: (cb) =>
        subscribe<{ tabs: Tab[]; activeTabId: string | null }>(IPC_EVENTS.TABS_UPDATED, cb),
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
      downloadsUpdated: (cb) => subscribe<DownloadItem[]>(IPC_EVENTS.DOWNLOADS_UPDATED, cb),
      shieldStatsUpdated: (cb) => subscribe<ShieldStats>(IPC_EVENTS.SHIELD_STATS_UPDATED, cb),
      shieldBlockedRequest: (cb) =>
        subscribe<BlockedRequestEvent>(IPC_EVENTS.SHIELD_BLOCKED_REQUEST, cb),
      findInPageResult: (cb) => subscribe<FindInPageResult>(IPC_EVENTS.FIND_IN_PAGE_RESULT, cb),
      shortcutTriggered: (cb) => subscribe<string>(IPC_EVENTS.SHORTCUT_TRIGGERED, cb),
      statusBarText: (cb) => subscribe<{ text: string }>(IPC_EVENTS.STATUS_BAR_TEXT, cb),
      overlayBackdrop: (cb) =>
        subscribe<{ dataUrl: string | null }>(IPC_EVENTS.OVERLAY_BACKDROP, cb),
      dismissOverlays: (cb) => subscribe<void>(IPC_EVENTS.DISMISS_OVERLAYS, cb),
      translateState: (cb) => subscribe<TranslateStatePayload>(IPC_EVENTS.TRANSLATE_STATE, cb),
      pageContextMenu: (cb) => subscribe<PageContextMenuPayload>(IPC_EVENTS.PAGE_CONTEXT_MENU, cb),
      vaultPasswordPrompt: (cb) =>
        subscribe<VaultPasswordPromptPayload | null>(IPC_EVENTS.VAULT_PASSWORD_PROMPT, cb),
      vaultAutofillState: (cb) =>
        subscribe<VaultAutofillStatePayload>(IPC_EVENTS.VAULT_AUTOFILL_STATE, cb),
    },
  };
}

/**
 * In-memory dev/test preview fallback used only when running outside the native Rust WebView2 host
 * (e.g. `pnpm dev` in a standard browser or Vitest unit tests).
 */
export function createPreviewFallbackAPI(): AetherAPI {
  let settings: BrowserSettings = structuredClone(DEFAULT_SETTINGS);
  let workspaces: Workspace[] = structuredClone(DEFAULT_WORKSPACES);
  let activeWorkspaceId = workspaces[0].id;
  let tabGroups: TabGroup[] = [];
  let closedTabs: ClosedTabEntry[] = [];
  let tabs: Tab[] = [
    {
      id: 'tab-preview-1',
      url: INTERNAL_NEW_TAB_URL,
      title: 'New Tab',
      favicon: '',
      isLoading: false,
      canGoBack: false,
      canGoForward: false,
      isPinned: false,
      isMuted: false,
      isAudible: false,
      isHibernated: false,
      groupId: null,
      workspaceId: activeWorkspaceId,
      memoryKB: 24576,
      cpuPercent: 0.1,
      lastActiveAt: Date.now(),
      isPrivate: false,
      zoomFactor: 1,
      blockedCount: 0,
    },
  ];
  let activeTabId: string | null = tabs[0].id;
  let splitView: SplitViewState = {
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  };
  let windowState: WindowState = {
    isMaximized: false,
    isFullScreen: false,
    isFocused: true,
    width: 1280,
    height: 800,
  };
  let bookmarks: Bookmark[] = [
    {
      id: 'bm-1',
      title: 'GitHub',
      url: 'https://github.com',
      folder: 'Bookmarks Bar',
      createdAt: Date.now() - 86400000,
    },
    {
      id: 'bm-2',
      title: 'MDN Web Docs',
      url: 'https://developer.mozilla.org',
      folder: 'Bookmarks Bar',
      createdAt: Date.now() - 43200000,
    },
  ];
  let history: HistoryEntry[] = [
    {
      id: 'h-1',
      url: 'https://github.com',
      title: 'GitHub',
      visitCount: 5,
      lastVisitedAt: Date.now() - 300_000,
    },
  ];
  let downloads: DownloadItem[] = [];
  let shieldConfig: ShieldConfig = structuredClone(DEFAULT_SHIELD_CONFIG);
  let shieldStats: ShieldStats = {
    totalBlocked: 142,
    adBlockCount: 84,
    trackerBlockCount: 51,
    cryptominerBlockCount: 5,
    malwareBlockCount: 2,
    httpsUpgrades: 19,
    trackingParamsStripped: 27,
    popupsBlocked: 4,
    cookieBannersBlocked: 12,
    estimatedBytesSaved: 18_400_000,
    estimatedTimeSavedMs: 9200,
    perTabBlocked: {},
  };
  let permissions: SitePermissionRecord[] = [];
  let vaultInitialized = false;
  let vaultUnlocked = false;
  let vaultEntries: VaultEntry[] = [];
  let boostsMap: Record<string, SiteBoostConfig> = readStorageJson(BOOSTS_STORAGE_KEY, {});
  let readingList: ReadingListItem[] = readStorageJson(READING_LIST_KEY, []);
  let notesText = (() => {
    try {
      return typeof localStorage !== 'undefined' ? localStorage.getItem(NOTES_KEY) ?? '' : '';
    } catch {
      return '';
    }
  })();
  let sessions: SessionSnapshot[] = readStorageJson(SESSIONS_STORAGE_KEY, []);

  const listeners = {
    tabs: new Set<(p: { tabs: Tab[]; activeTabId: string | null }) => void>(),
    groups: new Set<(g: TabGroup[]) => void>(),
    workspaces: new Set<(p: { workspaces: Workspace[]; activeWorkspaceId: string }) => void>(),
    split: new Set<(s: SplitViewState) => void>(),
    window: new Set<(s: WindowState) => void>(),
    settings: new Set<(s: BrowserSettings) => void>(),
    metrics: new Set<(m: SystemMetrics) => void>(),
    downloads: new Set<(d: DownloadItem[]) => void>(),
    shieldStats: new Set<(s: ShieldStats) => void>(),
  };

  const emitTabs = () => listeners.tabs.forEach((cb) => cb({ tabs: [...tabs], activeTabId }));
  const emitGroups = () => listeners.groups.forEach((cb) => cb([...tabGroups]));
  const emitWorkspaces = () =>
    listeners.workspaces.forEach((cb) => cb({ workspaces: [...workspaces], activeWorkspaceId }));
  const emitSplit = () => listeners.split.forEach((cb) => cb({ ...splitView }));
  const emitSettings = () => listeners.settings.forEach((cb) => cb({ ...settings }));

  const getMetrics = (): SystemMetrics => ({
    timestamp: Date.now(),
    totalCpuPercent: 0.2,
    totalMemoryMB: 48,
    gpuMemoryMB: 8,
    gpuCpuPercent: 0.1,
    activeTabCount: tabs.filter((t) => !t.isHibernated).length,
    hibernatedTabCount: tabs.filter((t) => t.isHibernated).length,
    estimatedMemorySavedMB: tabs.filter((t) => t.isHibernated).length * 95,
    estimatedCpuSavedPercent: tabs.filter((t) => t.isHibernated).length * 1.4,
    ecoMode: settings.eco.mode,
    processes: [
      { pid: 1001, type: 'Browser', name: 'Aether Native Host (Rust)', cpuPercent: 0.1, memoryKB: 18000 },
      { pid: 1002, type: 'GPU', name: 'WebView2 Compositor', cpuPercent: 0.1, memoryKB: 8400 },
      ...tabs
        .filter((t) => !t.isHibernated)
        .map((t, i) => ({
          pid: 2000 + i,
          type: 'Tab',
          name: t.title || t.url,
          cpuPercent: t.cpuPercent,
          memoryKB: t.memoryKB,
          tabId: t.id,
          tabTitle: t.title,
        })),
    ],
  });

  const noopUnsub = () => () => {};

  return {
    app: {
      async getSnapshot(): Promise<BrowserSnapshot> {
        return {
          tabs: [...tabs],
          activeTabId,
          tabGroups: [...tabGroups],
          workspaces: [...workspaces],
          activeWorkspaceId,
          splitView: { ...splitView },
          settings: { ...settings },
          windowState: { ...windowState },
          shieldStats: { ...shieldStats },
        };
      },
    },
    window: {
      startDrag() {},
      async minimize() {},
      async toggleMaximize() {
        windowState = { ...windowState, isMaximized: !windowState.isMaximized };
        listeners.window.forEach((cb) => cb({ ...windowState }));
        return windowState;
      },
      async close() {},
      async toggleFullScreen() {
        windowState = { ...windowState, isFullScreen: !windowState.isFullScreen };
        listeners.window.forEach((cb) => cb({ ...windowState }));
        return windowState;
      },
      async setInsets() {},
      async setOverlayVisible() {},
      async setOverlayCutouts() {},
    },
    tabs: {
      async create(options?: CreateTabOptions) {
        const wsId = options?.workspaceId ?? activeWorkspaceId;
        const ws = workspaces.find((w) => w.id === wsId);
        const tab: Tab = {
          id: `tab-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
          url: options?.url ?? INTERNAL_NEW_TAB_URL,
          title: options?.url && !options.url.startsWith('aether://') ? options.url : 'New Tab',
          favicon: '',
          isLoading: false,
          canGoBack: false,
          canGoForward: false,
          isPinned: options?.isPinned ?? false,
          isMuted: false,
          isAudible: false,
          isHibernated: false,
          groupId: options?.groupId ?? null,
          workspaceId: wsId,
          memoryKB: 24000,
          cpuPercent: 0.1,
          lastActiveAt: Date.now(),
          isPrivate: options?.isPrivate ?? ws?.isPrivate ?? false,
          zoomFactor: 1,
          blockedCount: 0,
          parentTabId: options?.parentTabId ?? null,
        };
        tabs = [...tabs, tab];
        if (options?.activate !== false) activeTabId = tab.id;
        emitTabs();
        return tab;
      },
      async close(tabId: string) {
        const target = tabs.find((t) => t.id === tabId);
        if (target && !target.isPrivate) {
          closedTabs = [
            {
              url: target.url,
              title: target.title,
              favicon: target.favicon,
              workspaceId: target.workspaceId,
              groupId: target.groupId,
              isPinned: target.isPinned,
              closedAt: Date.now(),
            },
            ...closedTabs,
          ].slice(0, 30);
        }
        tabs = tabs.filter((t) => t.id !== tabId);
        if (activeTabId === tabId) activeTabId = tabs[tabs.length - 1]?.id ?? null;
        emitTabs();
      },
      async closeToRight(tabId: string) {
        const idx = tabs.findIndex((t) => t.id === tabId);
        if (idx === -1) return 0;
        const targetWorkspaceId = tabs[idx].workspaceId;
        const toCloseIds = new Set<string>();
        const newlyClosed: ClosedTabEntry[] = [];

        for (let i = idx + 1; i < tabs.length; i++) {
          const candidate = tabs[i];
          if (candidate.workspaceId === targetWorkspaceId && !candidate.isPinned) {
            toCloseIds.add(candidate.id);
            if (!candidate.isPrivate) {
              newlyClosed.push({
                url: candidate.url,
                title: candidate.title,
                favicon: candidate.favicon,
                workspaceId: candidate.workspaceId,
                groupId: candidate.groupId,
                isPinned: candidate.isPinned,
                closedAt: Date.now(),
              });
            }
          }
        }

        if (toCloseIds.size === 0) return 0;
        if (newlyClosed.length > 0) {
          closedTabs = [...newlyClosed.reverse(), ...closedTabs].slice(0, 30);
        }
        tabs = tabs.filter((t) => !toCloseIds.has(t.id));
        if (activeTabId && toCloseIds.has(activeTabId)) {
          activeTabId = tabId;
        }
        emitTabs();
        return toCloseIds.size;
      },
      async activate(tabId: string) {
        tabs = tabs.map((t) =>
          t.id === tabId ? { ...t, isHibernated: false, lastActiveAt: Date.now() } : t
        );
        activeTabId = tabId;
        emitTabs();
      },
      async reopenClosed() {
        const entry = closedTabs.shift();
        if (!entry) return null;
        const tab: Tab = {
          id: `tab-${Date.now()}`,
          url: entry.url,
          title: entry.title,
          favicon: entry.favicon,
          isLoading: false,
          canGoBack: false,
          canGoForward: false,
          isPinned: entry.isPinned,
          isMuted: false,
          isAudible: false,
          isHibernated: false,
          groupId: entry.groupId,
          workspaceId: entry.workspaceId,
          memoryKB: 24000,
          cpuPercent: 0.1,
          lastActiveAt: Date.now(),
          isPrivate: false,
          zoomFactor: 1,
          blockedCount: 0,
        };
        tabs = [...tabs, tab];
        activeTabId = tab.id;
        emitTabs();
        return tab;
      },
      async getClosed() {
        return [...closedTabs];
      },
      async duplicate(tabId: string) {
        const src = tabs.find((t) => t.id === tabId);
        if (!src) return null;
        const copy: Tab = { ...src, id: `tab-${Date.now()}`, lastActiveAt: Date.now() };
        tabs = [...tabs, copy];
        activeTabId = copy.id;
        emitTabs();
        return copy;
      },
      async togglePin(tabId: string) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, isPinned: !t.isPinned } : t));
        emitTabs();
        return tabs.find((t) => t.id === tabId) ?? null;
      },
      async toggleMute(tabId: string) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, isMuted: !t.isMuted } : t));
        emitTabs();
        return tabs.find((t) => t.id === tabId) ?? null;
      },
      async reorder(tabId: string, toIndexOrId: number | string) {
        const fromIdx = tabs.findIndex((t) => t.id === tabId);
        if (fromIdx === -1) return;
        const toIdx =
          typeof toIndexOrId === 'string'
            ? tabs.findIndex((t) => t.id === toIndexOrId)
            : toIndexOrId;
        if (toIdx < 0 || toIdx >= tabs.length) return;
        const next = [...tabs];
        const [item] = next.splice(fromIdx, 1);
        next.splice(toIdx, 0, item);
        tabs = next;
        emitTabs();
      },
      async navigate(tabId: string, input: string) {
        const url = input.includes('://') ? input : `https://${input}`;
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, url, title: url } : t));
        emitTabs();
      },
      async goBack() {},
      async goForward() {},
      async reload() {},
      async stop() {},
      async setZoom(tabId: string, factor: number) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, zoomFactor: factor } : t));
        emitTabs();
        return factor;
      },
      async hibernate(tabId: string) {
        tabs = tabs.map((t) =>
          t.id === tabId ? { ...t, isHibernated: true, memoryKB: 2, cpuPercent: 0 } : t
        );
        emitTabs();
        return true;
      },
      async wake(tabId: string) {
        tabs = tabs.map((t) =>
          t.id === tabId ? { ...t, isHibernated: false, memoryKB: 24000 } : t
        );
        emitTabs();
        return true;
      },
      async hibernateInactive() {
        let count = 0;
        tabs = tabs.map((t) => {
          if (t.id !== activeTabId && !t.isPinned && !t.isHibernated) {
            count++;
            return { ...t, isHibernated: true, memoryKB: 2, cpuPercent: 0 };
          }
          return t;
        });
        emitTabs();
        return count;
      },
      async findInPage() {},
      async stopFind() {},
      async toggleDevTools() {},
      async captureScreenshot() {
        return null;
      },
      async print() {},
      async printToPdf() {
        return { ok: false, path: null };
      },
      async getReaderContent(tabId: string) {
        const t = tabs.find((x) => x.id === tabId);
        return {
          tabId,
          url: t?.url ?? '',
          title: t?.title ?? 'Reader Mode Preview',
          byline: 'Aether Reader Engine',
          siteName: 'Aether Browser',
          contentHtml:
            '<p>Reader Mode extracts clean, distraction-free typography from web articles.</p>',
          textContent:
            'Reader Mode extracts clean, distraction-free typography from web articles.',
          wordCount: 11,
          readingTimeMinutes: 1,
        };
      },
      async setGroup(tabId: string, groupId: string | null) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, groupId } : t));
        emitTabs();
      },
      async moveToWorkspace(tabId: string, workspaceId: string) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, workspaceId } : t));
        emitTabs();
      },
      async togglePip() {
        return { ok: false };
      },
      async translateInPlace() {
        return { ok: false, count: 0 };
      },
      async translateRestore() {
        return { ok: true };
      },
      async copyCleanUrl(_tabId: string, fallbackUrl = '') {
        return stripTrackingParamsLocal(fallbackUrl);
      },
    },
    groups: {
      async create(name: string, color: TabGroupColor, workspaceId?: string) {
        const g: TabGroup = {
          id: `grp-${Date.now()}`,
          name,
          color,
          collapsed: false,
          workspaceId: workspaceId ?? activeWorkspaceId,
        };
        tabGroups = [...tabGroups, g];
        emitGroups();
        return g;
      },
      async update(groupId: string, patch) {
        tabGroups = tabGroups.map((g) => (g.id === groupId ? { ...g, ...patch } : g));
        emitGroups();
        return tabGroups.find((g) => g.id === groupId) ?? null;
      },
      async delete(groupId: string) {
        tabGroups = tabGroups.filter((g) => g.id !== groupId);
        tabs = tabs.map((t) => (t.groupId === groupId ? { ...t, groupId: null } : t));
        emitGroups();
        emitTabs();
      },
    },
    workspaces: {
      async create(
        name: string,
        icon: string,
        color: TabGroupColor,
        isPrivate = false,
        strictIsolation = false
      ) {
        const id = `ws-${Date.now()}`;
        const ws: Workspace = {
          id,
          name,
          icon,
          color,
          partition: isPrivate ? `private:${id}` : `persist:${id}`,
          isPrivate,
          strictIsolation: isPrivate ? false : strictIsolation,
        };
        workspaces = [...workspaces, ws];
        emitWorkspaces();
        return ws;
      },
      async switch(workspaceId: string) {
        activeWorkspaceId = workspaceId;
        emitWorkspaces();
      },
      async update(workspaceId: string, patch) {
        workspaces = workspaces.map((w) => (w.id === workspaceId ? { ...w, ...patch } : w));
        emitWorkspaces();
        return workspaces.find((w) => w.id === workspaceId) ?? null;
      },
      async delete(workspaceId: string) {
        if (workspaces.length <= 1) return;
        workspaces = workspaces.filter((w) => w.id !== workspaceId);
        tabs = tabs.filter((t) => t.workspaceId !== workspaceId);
        if (activeWorkspaceId === workspaceId) activeWorkspaceId = workspaces[0].id;
        emitWorkspaces();
        emitTabs();
      },
    },
    splitView: {
      async enable(leftTabId?: string, rightTabId?: string) {
        splitView = {
          enabled: true,
          leftTabId: leftTabId ?? activeTabId,
          rightTabId: rightTabId ?? tabs.find((t) => t.id !== activeTabId)?.id ?? activeTabId,
          activePane: 'left',
          ratio: 0.5,
        };
        emitSplit();
        return splitView;
      },
      async disable() {
        splitView = {
          enabled: false,
          leftTabId: null,
          rightTabId: null,
          activePane: 'left',
          ratio: 0.5,
        };
        emitSplit();
        return splitView;
      },
      async setRatio(ratio: number) {
        splitView = { ...splitView, ratio: Math.max(0.2, Math.min(0.8, ratio)) };
        emitSplit();
        return splitView;
      },
      async swap() {
        splitView = {
          ...splitView,
          leftTabId: splitView.rightTabId,
          rightTabId: splitView.leftTabId,
        };
        emitSplit();
        return splitView;
      },
      async setActivePane(pane: 'left' | 'right') {
        splitView = { ...splitView, activePane: pane };
        emitSplit();
        return splitView;
      },
    },
    omnibox: {
      async suggest(): Promise<OmniboxSuggestion[]> {
        return [];
      },
    },
    bookmarks: {
      async list() {
        return [...bookmarks];
      },
      async add(b) {
        const entry: Bookmark = { ...b, id: `bm-${Date.now()}`, createdAt: Date.now() };
        bookmarks = [entry, ...bookmarks];
        return entry;
      },
      async remove(id: string) {
        bookmarks = bookmarks.filter((b) => b.id !== id);
        return true;
      },
      async update(id: string, patch) {
        bookmarks = bookmarks.map((b) => (b.id === id ? { ...b, ...patch } : b));
        return bookmarks.find((b) => b.id === id) ?? null;
      },
      async isBookmarked(url: string) {
        return bookmarks.some((b) => b.url === url);
      },
      async exportHtml() {
        return `<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p>${bookmarks
          .map((b) => `<DT><A HREF="${b.url}">${b.title}</A>`)
          .join('\n')}</DL><p>`;
      },
      async importHtml() {
        return 0;
      },
    },
    history: {
      async query(search?: string, limit = 200, workspaceId?: string | null) {
        const activeWs = workspaces.find((w) => w.id === activeWorkspaceId);
        if (activeWs?.isPrivate) return [];
        const isolatedIds = new Set(
          workspaces.filter((w) => w.strictIsolation || w.isPrivate).map((w) => w.id)
        );
        const targetWs = activeWs?.strictIsolation
          ? activeWorkspaceId
          : workspaceId && workspaceId !== 'all'
            ? isolatedIds.has(workspaceId) && workspaceId !== activeWorkspaceId
              ? null
              : workspaceId
            : null;
        const q = search?.trim().toLowerCase() ?? '';
        return history
          .filter((h) => {
            const effWs = h.workspaceId ?? 'ws-default';
            if (targetWs) {
              if (effWs !== targetWs) return false;
            } else if (isolatedIds.has(effWs)) {
              return false;
            }
            if (!q) return true;
            return h.title.toLowerCase().includes(q) || h.url.toLowerCase().includes(q);
          })
          .slice(0, limit);
      },
      async delete(id: string) {
        history = history.filter((h) => h.id !== id);
        return true;
      },
      async clear(_range?: 'hour' | 'day' | 'week' | 'all', workspaceId?: string | null) {
        if (workspaceId && workspaceId !== 'all') {
          history = history.filter((h) => (h.workspaceId ?? 'ws-default') !== workspaceId);
        } else {
          history = [];
        }
      },
    },
    downloads: {
      async list() {
        return [...downloads];
      },
      async pause() {
        return true;
      },
      async resume() {
        return true;
      },
      async cancel() {
        return true;
      },
      async open() {
        return true;
      },
      async showInFolder() {
        return true;
      },
      async clearCompleted() {
        downloads = downloads.filter((d) => d.state === 'progressing' || d.state === 'paused');
      },
    },
    settings: {
      async get() {
        return { ...settings };
      },
      async update(patch: Partial<BrowserSettings>) {
        settings = { ...settings, ...patch };
        emitSettings();
        return { ...settings };
      },
    },
    performance: {
      async getMetrics() {
        return getMetrics();
      },
      async setEcoMode(mode: EcoMode) {
        const policy: EcoPolicy = { ...ECO_MODE_PRESETS[mode] };
        settings = { ...settings, eco: policy };
        emitSettings();
        return policy;
      },
      async updateEcoPolicy(patch: Partial<EcoPolicy>) {
        settings = { ...settings, eco: { ...settings.eco, ...patch } };
        emitSettings();
        return settings.eco;
      },
      async updateLimiter(patch: Partial<ResourceLimiterConfig>) {
        settings = {
          ...settings,
          resourceLimiter: { ...settings.resourceLimiter, ...patch },
        };
        emitSettings();
        return settings.resourceLimiter;
      },
      async trimMemory() {
        return { ok: true, freedMB: 42 };
      },
      async killTab(tabId: string) {
        tabs = tabs.filter((t) => t.id !== tabId);
        emitTabs();
        return true;
      },
    },
    security: {
      async getShieldConfig() {
        return { ...shieldConfig };
      },
      async updateShieldConfig(patch: Partial<ShieldConfig>) {
        shieldConfig = { ...shieldConfig, ...patch };
        settings = { ...settings, shield: shieldConfig };
        emitSettings();
        return { ...shieldConfig };
      },
      async setSiteOverride(host: string, override: Partial<SiteShieldOverride> | null) {
        const nextOverrides = { ...shieldConfig.siteOverrides };
        if (!override) {
          delete nextOverrides[host];
        } else {
          nextOverrides[host] = {
            host,
            enabled: override.enabled ?? true,
            blockAds: override.blockAds ?? shieldConfig.blockAds,
            blockTrackers: override.blockTrackers ?? shieldConfig.blockTrackers,
            blockScripts: override.blockScripts ?? false,
            antiFingerprint: override.antiFingerprint ?? shieldConfig.antiFingerprint,
            blockThirdPartyCookies:
              override.blockThirdPartyCookies ?? shieldConfig.blockThirdPartyCookies,
            httpsOnly: override.httpsOnly ?? shieldConfig.httpsOnly,
          };
        }
        shieldConfig = { ...shieldConfig, siteOverrides: nextOverrides };
        settings = { ...settings, shield: shieldConfig };
        emitSettings();
        return { ...shieldConfig };
      },
      async toggleWhitelist(origin: string) {
        const exists = shieldConfig.customWhitelist.includes(origin);
        shieldConfig = {
          ...shieldConfig,
          customWhitelist: exists
            ? shieldConfig.customWhitelist.filter((o) => o !== origin)
            : [...shieldConfig.customWhitelist, origin],
        };
        settings = { ...settings, shield: shieldConfig };
        emitSettings();
        return !exists;
      },
      async getShieldStats() {
        return { ...shieldStats };
      },
      async resetShieldStats() {
        shieldStats = {
          ...shieldStats,
          totalBlocked: 0,
          adBlockCount: 0,
          trackerBlockCount: 0,
          cryptominerBlockCount: 0,
          malwareBlockCount: 0,
          popupsBlocked: 0,
          cookieBannersBlocked: 0,
        };
      },
      async getSiteInfo(url: string): Promise<SiteSecurityInfo> {
        const isInternal = url.startsWith('aether://');
        const isHttps = url.startsWith('https://');
        let origin = url;
        try {
          origin = new URL(url).origin;
        } catch {
          // keep raw
        }
        return {
          url,
          origin,
          state: isInternal ? 'internal' : isHttps ? 'secure' : 'insecure',
          isHttps,
          isWhitelisted: shieldConfig.customWhitelist.includes(origin),
          blockedOnPage: 0,
          permissions: permissions.filter((p) => p.origin === origin),
          mixedContent: false,
        };
      },
      async getPermissions(origin?: string) {
        return origin ? permissions.filter((p) => p.origin === origin) : [...permissions];
      },
      async setPermission(
        origin: string,
        permission: PermissionType,
        decision: PermissionDecision
      ) {
        permissions = [
          ...permissions.filter((p) => !(p.origin === origin && p.permission === permission)),
          { origin, permission, decision, updatedAt: Date.now() },
        ];
      },
      async clearPermissions(origin?: string) {
        permissions = origin ? permissions.filter((p) => p.origin !== origin) : [];
      },
      async clearBrowsingData(options: ClearBrowsingDataOptions) {
        if (options.history) history = [];
        if (options.closedTabs) closedTabs = [];
      },
      async panicBurn() {
        history = [];
        closedTabs = [];
        tabs = tabs.filter((t) => !t.isPrivate);
        emitTabs();
        return { ok: true };
      },
      async getAudit() {
        return {
          cspEnforced: true,
          sandboxEnabled: true,
          contextIsolation: true,
          nodeIntegrationDisabled: true,
          httpsOnly: shieldConfig.httpsOnly,
          antiFingerprint: shieldConfig.antiFingerprint,
          shieldEnabled: shieldConfig.enabled,
          vaultStatus: {
            initialized: vaultInitialized,
            unlocked: vaultUnlocked,
            entryCount: vaultEntries.length,
            usesSafeStorage: false,
            autoLockMinutes: 15,
            failedAttempts: 0,
            lockedUntil: null,
          },
        };
      },
      async getFilterLists(): Promise<FilterListsStatus> {
        return {
          totalRules: 6,
          lists: [
            { id: 'easylist', name: 'EasyList', ruleCount: 0 },
            { id: 'easyprivacy', name: 'EasyPrivacy', ruleCount: 0 },
            { id: 'ublock-filters', name: 'uBlock Filters', ruleCount: 0 },
            { id: 'ublock-quick-fixes', name: 'uBlock Quick Fixes', ruleCount: 0 },
            { id: 'adguard-turkish', name: 'AdGuard Turkish', ruleCount: 0 },
            { id: 'peter-lowe', name: "Peter Lowe's List", ruleCount: 0 },
          ],
        };
      },
      async updateFilterLists() {
        return { ok: true, totalRules: 0, lists: [] };
      },
    },
    vault: {
      async getStatus(): Promise<VaultStatus> {
        return {
          initialized: vaultInitialized,
          unlocked: vaultUnlocked,
          entryCount: vaultEntries.length,
          usesSafeStorage: false,
          autoLockMinutes: 15,
        };
      },
      async setup() {
        vaultInitialized = true;
        vaultUnlocked = true;
        return true;
      },
      async unlock() {
        vaultUnlocked = true;
        return true;
      },
      async lock() {
        vaultUnlocked = false;
      },
      async list(): Promise<VaultEntrySummary[]> {
        return vaultEntries.map(({ password: _p, totpSecret, ...rest }) => ({
          ...rest,
          hasTotp: Boolean(totpSecret),
        }));
      },
      async get(id: string) {
        return vaultEntries.find((e) => e.id === id) ?? null;
      },
      async save(entry) {
        const now = Date.now();
        if (entry.id) {
          vaultEntries = vaultEntries.map((e) =>
            e.id === entry.id ? { ...e, ...entry, updatedAt: now } : e
          );
          const updated = vaultEntries.find((e) => e.id === entry.id)!;
          const { password: _p, totpSecret, ...summary } = updated;
          return { ...summary, hasTotp: Boolean(totpSecret) };
        }
        const created: VaultEntry = {
          ...entry,
          id: `v-${now}`,
          createdAt: now,
          updatedAt: now,
          passwordUpdatedAt: now,
        };
        vaultEntries = [created, ...vaultEntries];
        const { password: _p, totpSecret, ...summary } = created;
        return { ...summary, hasTotp: Boolean(totpSecret) };
      },
      async delete(id: string) {
        vaultEntries = vaultEntries.filter((e) => e.id !== id);
        return true;
      },
      async generatePassword(length = 20, options) {
        const lower = options?.lowercase === false ? '' : 'abcdefghijkmnopqrstuvwxyz';
        const upper = options?.uppercase === false ? '' : 'ABCDEFGHJKLMNPQRSTUVWXYZ';
        const nums = options?.numbers === false ? '' : '23456789';
        const syms = options?.symbols === false ? '' : '!@#$%^&*()-_=+[]{}';
        const pool = lower + upper + nums + syms || 'abcdefghijkmnopqrstuvwxyz';
        let out = '';
        const arr = new Uint32Array(length);
        crypto.getRandomValues(arr);
        for (let i = 0; i < length; i++) {
          out += pool[arr[i] % pool.length];
        }
        return out;
      },
      async getTotp(id: string): Promise<TotpCode | null> {
        const found = vaultEntries.find((e) => e.id === id);
        if (!found?.totpSecret) return null;
        const period = 30;
        const remainingSecs = period - (Math.floor(Date.now() / 1000) % period);
        return { code: '000000', remainingSecs, period };
      },
      async commitPrompt(): Promise<VaultCommitPromptResult> {
        return { ok: true, action: 'saved' };
      },
      async dismissPrompt() {},
      async fillTab() {
        return { ok: true };
      },
      async getAutofillState(tabId?: string): Promise<VaultAutofillStatePayload> {
        const t = tabs.find((x) => x.id === (tabId ?? activeTabId));
        return {
          tabId: t?.id ?? null,
          origin: null,
          hasForm: false,
          locked: !vaultUnlocked,
          initialized: vaultInitialized,
          hasAnyEntries: vaultEntries.length > 0,
          entries: [],
        };
      },
      async getHealth(): Promise<VaultHealthReport> {
        const totpCount = vaultEntries.filter((e) => Boolean(e.totpSecret)).length;
        return {
          score: 100,
          totalEntries: vaultEntries.length,
          weakCount: 0,
          shortCount: 0,
          reusedCount: 0,
          oldCount: 0,
          missingTotpCount: Math.max(0, vaultEntries.length - totpCount),
          weakIds: [],
          reusedIds: [],
          oldIds: [],
          totpEnabledCount: totpCount,
          issues: [],
        };
      },
    },
    boosts: {
      async list() {
        return { ...boostsMap };
      },
      async save(origin, config) {
        boostsMap = { ...boostsMap, [origin]: normalizeBoostConfig(origin, config) };
        writeStorageJson(BOOSTS_STORAGE_KEY, boostsMap);
      },
      async delete(origin) {
        const next = { ...boostsMap };
        delete next[origin];
        boostsMap = next;
        writeStorageJson(BOOSTS_STORAGE_KEY, boostsMap);
      },
      async apply() {},
    },
    readingList: {
      async list() {
        return [...readingList];
      },
      async add(item) {
        const created: ReadingListItem = {
          id: `rl-${Date.now()}`,
          url: item.url,
          title: item.title || item.url,
          favicon: item.favicon,
          addedAt: Date.now(),
          isRead: false,
        };
        readingList = [created, ...readingList.filter((x) => x.url !== item.url)];
        writeStorageJson(READING_LIST_KEY, readingList);
        return created;
      },
      async toggleRead(id) {
        readingList = readingList.map((x) => (x.id === id ? { ...x, isRead: !x.isRead } : x));
        writeStorageJson(READING_LIST_KEY, readingList);
      },
      async delete(id) {
        readingList = readingList.filter((x) => x.id !== id);
        writeStorageJson(READING_LIST_KEY, readingList);
      },
    },
    notes: {
      async get() {
        return notesText;
      },
      async save(text) {
        notesText = text;
        try {
          if (typeof localStorage !== 'undefined') localStorage.setItem(NOTES_KEY, text);
        } catch {
          // ignore
        }
      },
    },
    sessions: {
      async list() {
        return [...sessions];
      },
      async save(name, fallbackTabs) {
        const created: SessionSnapshot = {
          id: `sess-${Date.now()}`,
          name,
          createdAt: Date.now(),
          tabs:
            fallbackTabs ??
            tabs
              .filter((t) => !t.isPrivate)
              .map((t) => ({ url: t.url, title: t.title })),
        };
        sessions = [created, ...sessions];
        writeStorageJson(SESSIONS_STORAGE_KEY, sessions);
        return created;
      },
      async restore(id) {
        const found = sessions.find((s) => s.id === id);
        if (!found) return;
        for (const t of found.tabs) {
          tabs = [
            ...tabs,
            {
              id: `tab-${Date.now()}-${Math.random().toString(36).slice(2, 5)}`,
              url: t.url,
              title: t.title,
              favicon: '',
              isLoading: false,
              canGoBack: false,
              canGoForward: false,
              isPinned: false,
              isMuted: false,
              isAudible: false,
              isHibernated: false,
              groupId: null,
              workspaceId: activeWorkspaceId,
              memoryKB: 24000,
              cpuPercent: 0.1,
              lastActiveAt: Date.now(),
              isPrivate: false,
              zoomFactor: 1,
              blockedCount: 0,
            },
          ];
        }
        emitTabs();
      },
      async delete(id) {
        sessions = sessions.filter((s) => s.id !== id);
        writeStorageJson(SESSIONS_STORAGE_KEY, sessions);
      },
      async restoreCrash() {
        return { ok: true, restoredCount: 0 };
      },
    },
    importer: {
      async detect() {
        return [];
      },
      async run(options) {
        return {
          browserId: options.browserId,
          bookmarksImported: 0,
          skippedDuplicates: 0,
          historyImported: 0,
          passwordsImported: 0,
        };
      },
    },
    media: {
      async list() {
        return tabs
          .filter((t) => t.isAudible || t.isMuted)
          .map((t) => ({
            tabId: t.id,
            title: t.title,
            url: t.url,
            favicon: t.favicon,
            isAudible: t.isAudible,
            isMuted: t.isMuted,
            isPaused: Boolean(t.mediaPaused),
            workspaceId: t.workspaceId,
          }));
      },
      async control(tabId, action) {
        if (action === 'mute' || action === 'unmute') {
          tabs = tabs.map((t) =>
            t.id === tabId ? { ...t, isMuted: action === 'mute' } : t
          );
          emitTabs();
        }
        return { ok: true };
      },
    },
    ai: {
      async chat(messages) {
        const last = messages[messages.length - 1]?.content ?? '';
        return {
          ok: true,
          message: `Preview AI response for: ${last.slice(0, 80)}`,
          provider: settings.aiProvider,
          model: settings.aiModel,
        };
      },
      async summarizeTab(tabId) {
        const t = tabs.find((x) => x.id === tabId);
        return {
          ok: true,
          message: `Summary unavailable in standalone preview for "${t?.title ?? tabId}".`,
          provider: settings.aiProvider,
          model: settings.aiModel,
        };
      },
    },
    on: {
      tabsUpdated(cb) {
        listeners.tabs.add(cb);
        return () => listeners.tabs.delete(cb);
      },
      groupsUpdated(cb) {
        listeners.groups.add(cb);
        return () => listeners.groups.delete(cb);
      },
      workspacesUpdated(cb) {
        listeners.workspaces.add(cb);
        return () => listeners.workspaces.delete(cb);
      },
      splitViewUpdated(cb) {
        listeners.split.add(cb);
        return () => listeners.split.delete(cb);
      },
      windowStateUpdated(cb) {
        listeners.window.add(cb);
        return () => listeners.window.delete(cb);
      },
      settingsUpdated(cb) {
        listeners.settings.add(cb);
        return () => listeners.settings.delete(cb);
      },
      metricsUpdated(cb) {
        listeners.metrics.add(cb);
        return () => listeners.metrics.delete(cb);
      },
      downloadsUpdated(cb) {
        listeners.downloads.add(cb);
        return () => listeners.downloads.delete(cb);
      },
      shieldStatsUpdated(cb) {
        listeners.shieldStats.add(cb);
        return () => listeners.shieldStats.delete(cb);
      },
      shieldBlockedRequest: noopUnsub,
      findInPageResult: noopUnsub,
      shortcutTriggered: noopUnsub,
      statusBarText: noopUnsub,
      overlayBackdrop: noopUnsub,
      dismissOverlays: noopUnsub,
      translateState: noopUnsub,
      pageContextMenu: noopUnsub,
      vaultPasswordPrompt: noopUnsub,
      vaultAutofillState: noopUnsub,
    },
  };
}

let cachedClient: AetherAPI | null = null;

/**
 * Returns the active AetherAPI transport:
 * 1. Native Rust WebView2 (`window.ipc.postMessage` + `window.__aetherResolve` / `window.__aetherEmit`)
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
  nativeInvokeRef = null;
  nativeSubscribeRef = null;
}

export function isNativeRustBridgeAvailable(): boolean {
  if (typeof window === 'undefined') return false;
  const win = window as unknown as NativeIpcWindow;
  return typeof win.ipc?.postMessage === 'function';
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
  async reorderTabs(fromId: string, toId: string): Promise<void> {
    await getAetherAPI().tabs.reorder(fromId, toId);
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
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>(IPC_INVOKE.TAB_TRANSLATE, tabId, targetLang);
    }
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
    if (nativeInvokeRef) {
      return await nativeInvokeRef<{ ok?: boolean; translatedText?: string }>(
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
    if (nativeInvokeRef) {
      const raw = await nativeInvokeRef<unknown>(IPC_INVOKE.TAB_CONTEXT_ACTION, {
        tabId,
        action,
        payload,
      });
      return normalizeContextActionResult(raw);
    }
    if (action === 'copy-text' && payload && typeof navigator !== 'undefined') {
      await navigator.clipboard?.writeText(payload).catch(() => {});
      return { ok: true };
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
