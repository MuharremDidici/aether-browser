import { IPC_EVENTS, IPC_INVOKE, type AetherAPI, type CreateTabOptions } from '@shared/ipc';
import {
  DEFAULT_SETTINGS,
  DEFAULT_SHIELD_CONFIG,
  DEFAULT_WORKSPACES,
  ECO_MODE_PRESETS,
  INTERNAL_NEW_TAB_URL,
} from '@shared/constants';
import type {
  Bookmark,
  BrowserSettings,
  BrowserSnapshot,
  ChromeLayoutInsets,
  ClosedTabEntry,
  DownloadItem,
  EcoMode,
  EcoPolicy,
  FindInPageResult,
  HistoryEntry,
  OmniboxSuggestion,
  ReaderModeContent,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabGroup,
  TabGroupColor,
  WindowState,
  Workspace,
} from '@shared/types';
import type {
  BlockedRequestEvent,
  PermissionDecision,
  PermissionType,
  SecurityAuditSummary,
  ShieldConfig,
  ShieldStats,
  SitePermissionRecord,
  SiteSecurityInfo,
  VaultEntry,
  VaultEntrySummary,
  VaultStatus,
} from '@shared/security-types';

interface NativeIpcWindow {
  aether?: AetherAPI;
  ipc?: {
    postMessage: (message: string) => void;
  };
  __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
  __aetherEmit?: (channel: string, payload: unknown) => void;
}

const RPC_TIMEOUT_MS = 30_000;

let nativeInvokeRef: (<T>(channel: string, ...args: unknown[]) => Promise<T>) | null = null;
let nativeSubscribeRef: (<T>(channel: string, cb: (payload: T) => void) => () => void) | null = null;

/**
 * Native Rust + WebView2 (wry) JSON-RPC bridge implementing the full `AetherAPI`.
 * - Outgoing invokes: `window.ipc.postMessage(JSON.stringify({ id, channel, args }))`
 * - Incoming responses: `window.__aetherResolve(id, ok, payload)`
 * - Incoming push events: `window.__aetherEmit(channel, payload)`
 */
function createNativeRustAPI(ipc: { postMessage: (message: string) => void }): AetherAPI {
  let reqSeq = 0;
  const pending = new Map<
    string,
    {
      resolve: (value: unknown) => void;
      reject: (reason: Error) => void;
      timer: number;
    }
  >();
  const eventListeners = new Map<string, Set<(payload: unknown) => void>>();

  const win = window as unknown as NativeIpcWindow;

  win.__aetherResolve = (id: string, ok: boolean, payload: unknown) => {
    const entry = pending.get(id);
    if (!entry) return;
    pending.delete(id);
    window.clearTimeout(entry.timer);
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

  win.__aetherEmit = (channel: string, payload: unknown) => {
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
      const timer = window.setTimeout(() => {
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
        window.clearTimeout(timer);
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
      minimize: () => invoke<void>(IPC_INVOKE.WINDOW_MINIMIZE),
      toggleMaximize: () => invoke<WindowState>(IPC_INVOKE.WINDOW_MAXIMIZE_TOGGLE),
      close: () => invoke<void>(IPC_INVOKE.WINDOW_CLOSE),
      toggleFullScreen: () => invoke<WindowState>(IPC_INVOKE.WINDOW_FULLSCREEN_TOGGLE),
      setInsets: (insets: ChromeLayoutInsets) => invoke<void>(IPC_INVOKE.WINDOW_SET_INSETS, insets),
      setOverlayVisible: (visible: boolean) =>
        invoke<void>(IPC_INVOKE.WINDOW_SET_OVERLAY_VISIBLE, visible),
    },
    tabs: {
      create: (options?: CreateTabOptions) => invoke<Tab>(IPC_INVOKE.TAB_CREATE, options),
      close: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_CLOSE, tabId),
      activate: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_ACTIVATE, tabId),
      reopenClosed: () => invoke<Tab | null>(IPC_INVOKE.TAB_REOPEN_CLOSED),
      duplicate: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_DUPLICATE, tabId),
      togglePin: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_PIN_TOGGLE, tabId),
      toggleMute: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_MUTE_TOGGLE, tabId),
      reorder: (tabId: string, toIndex: number) =>
        invoke<void>(IPC_INVOKE.TAB_REORDER, tabId, toIndex),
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
      captureScreenshot: (tabId: string) =>
        invoke<{ savedPath: string; dataUrl: string } | null>(
          IPC_INVOKE.TAB_CAPTURE_SCREENSHOT,
          tabId
        ),
      print: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_PRINT, tabId),
      printToPdf: (tabId: string) => invoke<string | null>(IPC_INVOKE.TAB_PRINT_TO_PDF, tabId),
      getReaderContent: (tabId: string) =>
        invoke<ReaderModeContent | null>(IPC_INVOKE.TAB_GET_READER_CONTENT, tabId),
      setGroup: (tabId: string, groupId: string | null) =>
        invoke<void>(IPC_INVOKE.TAB_SET_GROUP, tabId, groupId),
      moveToWorkspace: (tabId: string, workspaceId: string) =>
        invoke<void>(IPC_INVOKE.TAB_MOVE_TO_WORKSPACE, tabId, workspaceId),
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
      create: (name: string, icon: string, color: TabGroupColor, isPrivate?: boolean) =>
        invoke<Workspace>(IPC_INVOKE.WORKSPACE_CREATE, name, icon, color, isPrivate),
      switch: (workspaceId: string) => invoke<void>(IPC_INVOKE.WORKSPACE_SWITCH, workspaceId),
      update: (workspaceId: string, patch: Partial<Pick<Workspace, 'name' | 'icon' | 'color'>>) =>
        invoke<Workspace | null>(IPC_INVOKE.WORKSPACE_UPDATE, workspaceId, patch),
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
      query: (search?: string, limit?: number) =>
        invoke<HistoryEntry[]>(IPC_INVOKE.HISTORY_QUERY, search, limit),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.HISTORY_DELETE, id),
      clear: (range?: 'hour' | 'day' | 'week' | 'all') =>
        invoke<void>(IPC_INVOKE.HISTORY_CLEAR, range),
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
    },
    security: {
      getShieldConfig: () => invoke<ShieldConfig>(IPC_INVOKE.SECURITY_GET_SHIELD_CONFIG),
      updateShieldConfig: (patch: Partial<ShieldConfig>) =>
        invoke<ShieldConfig>(IPC_INVOKE.SECURITY_UPDATE_SHIELD_CONFIG, patch),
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
      clearBrowsingData: (options: {
        cookies?: boolean;
        cache?: boolean;
        storage?: boolean;
        partition?: string;
      }) => invoke<void>(IPC_INVOKE.SECURITY_CLEAR_BROWSING_DATA, options),
      getAudit: () => invoke<SecurityAuditSummary>(IPC_INVOKE.SECURITY_GET_AUDIT),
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
      generatePassword: (
        length?: number,
        options?: { symbols?: boolean; numbers?: boolean; uppercase?: boolean }
      ) => invoke<string>(IPC_INVOKE.VAULT_GENERATE_PASSWORD, length, options),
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
    },
  };
}

function createPreviewFallbackAPI(): AetherAPI {
  let settings: BrowserSettings = structuredClone(DEFAULT_SETTINGS);
  let workspaces: Workspace[] = structuredClone(DEFAULT_WORKSPACES);
  let activeWorkspaceId = workspaces[0].id;
  let tabGroups: TabGroup[] = [];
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
    { id: 'bm-1', title: 'GitHub', url: 'https://github.com', folder: 'Bookmarks Bar', createdAt: Date.now() - 86400000 },
    { id: 'bm-2', title: 'MDN Web Docs', url: 'https://developer.mozilla.org', folder: 'Bookmarks Bar', createdAt: Date.now() - 43200000 },
    { id: 'bm-3', title: 'Wikipedia', url: 'https://en.wikipedia.org', folder: 'Bookmarks Bar', createdAt: Date.now() - 21600000 },
  ];
  let history: HistoryEntry[] = [
    { id: 'h-1', url: 'https://github.com', title: 'GitHub', visitCount: 5, lastVisitedAt: Date.now() - 300_000 },
    { id: 'h-2', url: 'https://developer.mozilla.org', title: 'MDN Web Docs', visitCount: 3, lastVisitedAt: Date.now() - 3_600_000 },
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
    estimatedBytesSaved: 18_400_000,
    estimatedTimeSavedMs: 9200,
    perTabBlocked: {},
  };
  let permissions: SitePermissionRecord[] = [];
  let vaultInitialized = false;
  let vaultUnlocked = false;
  let vaultEntries: VaultEntry[] = [];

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
  const emitWorkspaces = () => listeners.workspaces.forEach((cb) => cb({ workspaces: [...workspaces], activeWorkspaceId }));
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
        };
        tabs = [...tabs, tab];
        if (options?.activate !== false) activeTabId = tab.id;
        emitTabs();
        return tab;
      },
      async close(tabId: string) {
        tabs = tabs.filter((t) => t.id !== tabId);
        if (activeTabId === tabId) activeTabId = tabs[tabs.length - 1]?.id ?? null;
        emitTabs();
      },
      async activate(tabId: string) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, isHibernated: false, lastActiveAt: Date.now() } : t));
        activeTabId = tabId;
        emitTabs();
      },
      async reopenClosed() {
        return null;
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
      async reorder() {},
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
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, isHibernated: true, memoryKB: 2, cpuPercent: 0 } : t));
        emitTabs();
        return true;
      },
      async wake(tabId: string) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, isHibernated: false, memoryKB: 24000 } : t));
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
        return null;
      },
      async getReaderContent(tabId: string) {
        const t = tabs.find((x) => x.id === tabId);
        return {
          tabId,
          url: t?.url ?? '',
          title: t?.title ?? 'Reader Mode Preview',
          byline: 'Aether Reader Engine',
          siteName: 'Aether Browser',
          contentHtml: '<p>Reader Mode extracts clean, distraction-free typography from web articles.</p>',
          textContent: 'Reader Mode extracts clean, distraction-free typography from web articles.',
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
      async create(name: string, icon: string, color: TabGroupColor, isPrivate = false) {
        const ws: Workspace = {
          id: `ws-${Date.now()}`,
          name,
          icon,
          color,
          partition: isPrivate ? `aether-private-${Date.now()}` : `persist:ws-${Date.now()}`,
          isPrivate,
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
        if (activeWorkspaceId === workspaceId) activeWorkspaceId = workspaces[0].id;
        emitWorkspaces();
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
        splitView = { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left', ratio: 0.5 };
        emitSplit();
        return splitView;
      },
      async setRatio(ratio: number) {
        splitView = { ...splitView, ratio: Math.max(0.2, Math.min(0.8, ratio)) };
        emitSplit();
        return splitView;
      },
      async swap() {
        splitView = { ...splitView, leftTabId: splitView.rightTabId, rightTabId: splitView.leftTabId };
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
      async query(search?: string) {
        if (!search) return [...history];
        const q = search.toLowerCase();
        return history.filter((h) => h.title.toLowerCase().includes(q) || h.url.toLowerCase().includes(q));
      },
      async delete(id: string) {
        history = history.filter((h) => h.id !== id);
        return true;
      },
      async clear() {
        history = [];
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
      async toggleWhitelist(origin: string) {
        const exists = shieldConfig.customWhitelist.includes(origin);
        shieldConfig = {
          ...shieldConfig,
          customWhitelist: exists
            ? shieldConfig.customWhitelist.filter((o) => o !== origin)
            : [...shieldConfig.customWhitelist, origin],
        };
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
      async setPermission(origin: string, permission: PermissionType, decision: PermissionDecision) {
        permissions = [
          ...permissions.filter((p) => !(p.origin === origin && p.permission === permission)),
          { origin, permission, decision, updatedAt: Date.now() },
        ];
      },
      async clearPermissions(origin?: string) {
        permissions = origin ? permissions.filter((p) => p.origin !== origin) : [];
      },
      async clearBrowsingData() {},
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
          },
        };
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
        return vaultEntries.map(({ password: _p, ...rest }) => rest);
      },
      async get(id: string) {
        return vaultEntries.find((e) => e.id === id) ?? null;
      },
      async save(entry) {
        const now = Date.now();
        if (entry.id) {
          vaultEntries = vaultEntries.map((e) => (e.id === entry.id ? { ...e, ...entry, updatedAt: now } : e));
          const updated = vaultEntries.find((e) => e.id === entry.id)!;
          const { password: _p, ...summary } = updated;
          return summary;
        }
        const created: VaultEntry = { ...entry, id: `v-${now}`, createdAt: now, updatedAt: now };
        vaultEntries = [created, ...vaultEntries];
        const { password: _p, ...summary } = created;
        return summary;
      },
      async delete(id: string) {
        vaultEntries = vaultEntries.filter((e) => e.id !== id);
        return true;
      },
      async generatePassword(length = 20, options) {
        const lower = 'abcdefghijkmnopqrstuvwxyz';
        const upper = options?.uppercase === false ? '' : 'ABCDEFGHJKLMNPQRSTUVWXYZ';
        const nums = options?.numbers === false ? '' : '23456789';
        const syms = options?.symbols === false ? '' : '!@#$%^&*()-_=+[]{}';
        const pool = lower + upper + nums + syms;
        let out = '';
        const arr = new Uint32Array(length);
        crypto.getRandomValues(arr);
        for (let i = 0; i < length; i++) {
          out += pool[arr[i] % pool.length];
        }
        return out;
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
    },
  };
}

let cachedClient: AetherAPI | null = null;

/**
 * Returns the active AetherAPI transport:
 * 1. Electron preload (`window.aether`)
 * 2. Native Rust WebView2 (`window.ipc.postMessage` + `window.__aetherResolve` / `window.__aetherEmit`)
 * 3. Standalone browser preview fallback
 */
export function getAetherAPI(): AetherAPI {
  if (cachedClient) return cachedClient;
  if (typeof window !== 'undefined') {
    const win = window as unknown as NativeIpcWindow;
    if (win.aether) {
      cachedClient = win.aether;
      return cachedClient;
    }
    if (typeof win.ipc?.postMessage === 'function') {
      cachedClient = createNativeRustAPI(win.ipc);
      return cachedClient;
    }
  }
  cachedClient = createPreviewFallbackAPI();
  return cachedClient;
}

export function isNativeRustBridgeAvailable(): boolean {
  if (typeof window === 'undefined') return false;
  const win = window as unknown as NativeIpcWindow;
  return !win.aether && typeof win.ipc?.postMessage === 'function';
}

export function isElectronBridgeAvailable(): boolean {
  return (
    typeof window !== 'undefined' &&
    Boolean((window as unknown as NativeIpcWindow).aether)
  );
}

/**
 * Initiates native OS window drag on the frameless titlebar (wry / Windows).
 * Safe no-op in Electron (which uses CSS `-webkit-app-region: drag`) or standalone preview.
 */
export function startWindowDrag(): void {
  if (typeof window === 'undefined') return;
  const win = window as unknown as NativeIpcWindow;
  if (!win.aether && typeof win.ipc?.postMessage === 'function') {
    try {
      win.ipc.postMessage(
        JSON.stringify({ id: `drag_${Date.now()}`, channel: 'window:start-drag', args: [] })
      );
    } catch {
      // ignore drag errors
    }
  }
}

export interface ReadingListItem {
  id: string;
  url: string;
  title: string;
  favicon?: string;
  addedAt: number;
  isRead: boolean;
}

export interface CustomSearchEngine {
  id: string;
  name: string;
  keyword: string;
  searchUrl: string;
}

export type UserAgentPreset = 'default' | 'chrome-win' | 'chrome-mac' | 'mobile-ios';

export interface PageContextMenuPayload {
  x: number;
  y: number;
  kind: 'page' | 'image' | 'selectedText' | 'audio' | 'video' | 'other';
  linkUri?: string | null;
  srcUri?: string | null;
  selectionText?: string | null;
  isEditable: boolean;
  pageUrl: string;
  canGoBack: boolean;
  canGoForward: boolean;
  tabId: string;
}

export interface TranslateStatePayload {
  tabId: string;
  translated: boolean;
  targetLang: string;
  count?: number;
}

export interface SiteBoostConfig {
  forceDark: boolean;
  fontScale: number; // 85..140
  sepiaTint: boolean;
  grayscale: boolean;
  hideImages: boolean;
  customCss: string;
}

export const DEFAULT_BOOST_CONFIG: SiteBoostConfig = {
  forceDark: false,
  fontScale: 100,
  sepiaTint: false,
  grayscale: false,
  hideImages: false,
  customCss: '',
};

export function compileBoostCss(cfg: SiteBoostConfig): string {
  const rules: string[] = [];
  const filters: string[] = [];
  if (cfg.forceDark) filters.push('invert(0.92) hue-rotate(180deg)');
  if (cfg.sepiaTint) filters.push('sepia(0.28) contrast(0.96)');
  if (cfg.grayscale) filters.push('grayscale(1)');
  if (filters.length > 0) {
    rules.push(`html { filter: ${filters.join(' ')} !important; }`);
  }
  if (cfg.forceDark) {
    rules.push(
      `img, video, picture, canvas, svg, [style*="background-image"] { filter: invert(1) hue-rotate(180deg) !important; }`
    );
  }
  if (cfg.fontScale && cfg.fontScale !== 100) {
    rules.push(`html { font-size: ${cfg.fontScale}% !important; }`);
  }
  if (cfg.hideImages) {
    rules.push(`img, picture, svg, video { opacity: 0.04 !important; }`);
  }
  if (cfg.customCss.trim()) {
    rules.push(cfg.customCss.trim());
  }
  return rules.join('\n');
}

export function isBoostActive(cfg?: SiteBoostConfig | null): boolean {
  if (!cfg) return false;
  return (
    cfg.forceDark ||
    cfg.fontScale !== 100 ||
    cfg.sepiaTint ||
    cfg.grayscale ||
    cfg.hideImages ||
    cfg.customCss.trim().length > 0
  );
}

const BOOSTS_STORAGE_KEY = 'aether.siteBoosts';

function readLocalBoosts(): Record<string, SiteBoostConfig> {
  try {
    const raw = localStorage.getItem(BOOSTS_STORAGE_KEY);
    return raw ? (JSON.parse(raw) as Record<string, SiteBoostConfig>) : {};
  } catch {
    return {};
  }
}

function writeLocalBoosts(map: Record<string, SiteBoostConfig>): void {
  try {
    localStorage.setItem(BOOSTS_STORAGE_KEY, JSON.stringify(map));
  } catch {
    // ignore
  }
}

export interface FilterListInfo {
  id: string;
  name: string;
  ruleCount: number;
  updatedAt?: number;
}

export interface FilterListsStatus {
  totalRules: number;
  lists: FilterListInfo[];
}

export interface SessionSnapshot {
  id: string;
  name: string;
  createdAt: number;
  tabs: Array<{ url: string; title: string }>;
}

const SESSIONS_STORAGE_KEY = 'aether.savedSessions';

function readLocalSessions(): SessionSnapshot[] {
  try {
    const raw = localStorage.getItem(SESSIONS_STORAGE_KEY);
    return raw ? (JSON.parse(raw) as SessionSnapshot[]) : [];
  } catch {
    return [];
  }
}

function writeLocalSessions(items: SessionSnapshot[]): void {
  try {
    localStorage.setItem(SESSIONS_STORAGE_KEY, JSON.stringify(items));
  } catch {
    // ignore
  }
}

export type ExtendedBrowserSettings = BrowserSettings & {
  language?: string;
  customSearchEngines?: CustomSearchEngine[];
  userAgentPreset?: UserAgentPreset;
};

const READING_LIST_KEY = 'aether.readingList';
const NOTES_KEY = 'aether.quickNotes';

function readLocalReadingList(): ReadingListItem[] {
  try {
    const raw = localStorage.getItem(READING_LIST_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function writeLocalReadingList(items: ReadingListItem[]): void {
  try {
    localStorage.setItem(READING_LIST_KEY, JSON.stringify(items));
  } catch {
    // ignore
  }
}

/**
 * Extended v3 Native Rust parity IPC helpers (DnD reorder, closed tabs, PiP, PDF, Translate,
 * Reading List, Quick Notes, Clear Data, Link Hover Status Bar).
 * Gracefully falls back in Electron / standalone preview mode.
 */
export const aetherExtras = {
  async reorderTabs(fromId: string, toId: string): Promise<void> {
    getAetherAPI();
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>('tabs:reorder', fromId, toId);
    }
  },
  async getClosedTabs(): Promise<ClosedTabEntry[]> {
    getAetherAPI();
    if (nativeInvokeRef) {
      try {
        return await nativeInvokeRef<ClosedTabEntry[]>('tabs:get-closed');
      } catch {
        return [];
      }
    }
    return [];
  },
  async pip(tabId: string): Promise<{ ok?: boolean }> {
    getAetherAPI();
    if (nativeInvokeRef) {
      return await nativeInvokeRef<{ ok?: boolean }>('tab:pip', tabId);
    }
    return { ok: false };
  },
  async savePdf(tabId: string): Promise<{ ok?: boolean; path?: string }> {
    const api = getAetherAPI();
    if (nativeInvokeRef) {
      return await nativeInvokeRef<{ ok?: boolean; path?: string }>('tab:save-pdf', tabId);
    }
    const path = await api.tabs.printToPdf(tabId);
    return { ok: Boolean(path), path: path ?? undefined };
  },
  async translate(tabId: string, targetLang: string): Promise<void> {
    getAetherAPI();
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>('tab:translate', tabId, targetLang);
    }
  },
  async clearBrowsingData(options?: {
    range?: 'hour' | 'day' | 'week' | 'all';
    history?: boolean;
    cookies?: boolean;
    cache?: boolean;
  }): Promise<void> {
    const api = getAetherAPI();
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>('privacy:clear-browsing-data', options ?? {});
      return;
    }
    if (options?.history !== false) {
      await api.history.clear(options?.range ?? 'all');
    }
    if (options?.cookies || options?.cache) {
      await api.security.clearBrowsingData({
        cookies: options.cookies,
        cache: options.cache,
      });
    }
  },
  readingList: {
    async list(): Promise<ReadingListItem[]> {
      getAetherAPI();
      if (nativeInvokeRef) {
        try {
          return await nativeInvokeRef<ReadingListItem[]>('reading-list:list');
        } catch {
          return readLocalReadingList();
        }
      }
      return readLocalReadingList();
    },
    async add(item: { url: string; title: string; favicon?: string }): Promise<ReadingListItem> {
      getAetherAPI();
      if (nativeInvokeRef) {
        try {
          return await nativeInvokeRef<ReadingListItem>('reading-list:add', item);
        } catch {
          // fallback below
        }
      }
      const created: ReadingListItem = {
        id: `rl-${Date.now()}`,
        url: item.url,
        title: item.title || item.url,
        favicon: item.favicon,
        addedAt: Date.now(),
        isRead: false,
      };
      const list = [created, ...readLocalReadingList().filter((x) => x.url !== item.url)];
      writeLocalReadingList(list);
      return created;
    },
    async toggleRead(id: string): Promise<void> {
      getAetherAPI();
      if (nativeInvokeRef) {
        try {
          await nativeInvokeRef<void>('reading-list:toggle-read', id);
          return;
        } catch {
          // fallback below
        }
      }
      const list = readLocalReadingList().map((x) =>
        x.id === id ? { ...x, isRead: !x.isRead } : x
      );
      writeLocalReadingList(list);
    },
    async delete(id: string): Promise<void> {
      getAetherAPI();
      if (nativeInvokeRef) {
        try {
          await nativeInvokeRef<void>('reading-list:delete', id);
          return;
        } catch {
          // fallback below
        }
      }
      writeLocalReadingList(readLocalReadingList().filter((x) => x.id !== id));
    },
  },
  notes: {
    async get(): Promise<string> {
      getAetherAPI();
      if (nativeInvokeRef) {
        try {
          const res = await nativeInvokeRef<string | { text?: string }>('notes:get');
          return typeof res === 'string' ? res : res?.text ?? '';
        } catch {
          // fallback
        }
      }
      try {
        return localStorage.getItem(NOTES_KEY) ?? '';
      } catch {
        return '';
      }
    },
    async save(text: string): Promise<void> {
      getAetherAPI();
      if (nativeInvokeRef) {
        try {
          await nativeInvokeRef<void>('notes:save', text);
          return;
        } catch {
          // fallback
        }
      }
      try {
        localStorage.setItem(NOTES_KEY, text);
      } catch {
        // ignore
      }
    },
  },
  onStatusBarText(cb: (payload: { text: string }) => void): () => void {
    getAetherAPI();
    if (nativeSubscribeRef) {
      return nativeSubscribeRef<{ text: string }>('event:status-bar-text', cb);
    }
    return () => {};
  },
  onOverlayBackdrop(cb: (payload: { dataUrl: string | null }) => void): () => void {
    getAetherAPI();
    if (nativeSubscribeRef) {
      return nativeSubscribeRef<{ dataUrl: string | null }>('event:overlay-backdrop', cb);
    }
    return () => {};
  },
  async translateInPlace(tabId: string, targetLang: string): Promise<{ ok?: boolean; count?: number }> {
    getAetherAPI();
    if (nativeInvokeRef) {
      return await nativeInvokeRef<{ ok?: boolean; count?: number }>('tab:translate-in-place', {
        tabId,
        targetLang,
      });
    }
    return { ok: false };
  },
  async translateRestore(tabId: string): Promise<{ ok?: boolean }> {
    getAetherAPI();
    if (nativeInvokeRef) {
      return await nativeInvokeRef<{ ok?: boolean }>('tab:translate-restore', { tabId });
    }
    return { ok: false };
  },
  async translateText(
    text: string,
    targetLang: string
  ): Promise<{ ok?: boolean; translatedText?: string }> {
    getAetherAPI();
    if (nativeInvokeRef) {
      return await nativeInvokeRef<{ ok?: boolean; translatedText?: string }>('translate:text', {
        text,
        targetLang,
      });
    }
    return { ok: true, translatedText: text };
  },
  async pageContextAction(
    tabId: string,
    action: string,
    payload?: string
  ): Promise<{ ok?: boolean; path?: string }> {
    getAetherAPI();
    if (nativeInvokeRef) {
      return await nativeInvokeRef<{ ok?: boolean; path?: string }>('tab:context-action', {
        tabId,
        action,
        payload,
      });
    }
    if (action === 'copy-text' && payload) {
      await navigator.clipboard.writeText(payload).catch(() => {});
      return { ok: true };
    }
    return { ok: false };
  },
  onTranslateState(cb: (payload: TranslateStatePayload) => void): () => void {
    getAetherAPI();
    if (nativeSubscribeRef) {
      return nativeSubscribeRef<TranslateStatePayload>('event:translate-state', cb);
    }
    return () => {};
  },
  onPageContextMenu(cb: (payload: PageContextMenuPayload) => void): () => void {
    getAetherAPI();
    if (nativeSubscribeRef) {
      return nativeSubscribeRef<PageContextMenuPayload>('event:page-context-menu', cb);
    }
    return () => {};
  },
  async applyBoost(tabId: string, css: string): Promise<void> {
    getAetherAPI();
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>('tab:apply-boost', { tabId, css }).catch(() => {});
    }
  },
  async listBoosts(): Promise<Record<string, SiteBoostConfig>> {
    getAetherAPI();
    if (nativeInvokeRef) {
      try {
        const res = await nativeInvokeRef<Record<string, SiteBoostConfig>>('boosts:list');
        if (res && typeof res === 'object') return res;
      } catch {
        // fallback
      }
    }
    return readLocalBoosts();
  },
  async saveBoost(origin: string, config: SiteBoostConfig): Promise<void> {
    const local = readLocalBoosts();
    local[origin] = config;
    writeLocalBoosts(local);
    getAetherAPI();
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>('boosts:save', { origin, config }).catch(() => {});
    }
  },
  async deleteBoost(origin: string): Promise<void> {
    const local = readLocalBoosts();
    delete local[origin];
    writeLocalBoosts(local);
    getAetherAPI();
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>('boosts:delete', origin).catch(() => {});
    }
  },
  async copyCleanUrl(tabId: string, fallbackUrl: string): Promise<string> {
    getAetherAPI();
    if (nativeInvokeRef) {
      try {
        const res = await nativeInvokeRef<string | { url?: string }>('tab:copy-clean-url', {
          tabId,
        });
        if (typeof res === 'string' && res) return res;
        if (res && typeof res === 'object' && res.url) return res.url;
      } catch {
        // fallback
      }
    }
    let clean = fallbackUrl;
    try {
      const u = new URL(fallbackUrl);
      const stripKeys = [
        'utm_source',
        'utm_medium',
        'utm_campaign',
        'utm_term',
        'utm_content',
        'fbclid',
        'gclid',
        'mc_cid',
        'mc_eid',
        'igshid',
        'si',
      ];
      stripKeys.forEach((k) => u.searchParams.delete(k));
      clean = u.toString();
    } catch {
      // keep raw
    }
    await navigator.clipboard.writeText(clean).catch(() => {});
    return clean;
  },
  async getFilterLists(): Promise<FilterListsStatus> {
    getAetherAPI();
    if (nativeInvokeRef) {
      try {
        const res = await nativeInvokeRef<FilterListsStatus>('shield:get-filter-lists');
        if (res && Array.isArray(res.lists)) return res;
      } catch {
        // fallback
      }
    }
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
  async updateFilterLists(): Promise<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }> {
    getAetherAPI();
    if (nativeInvokeRef) {
      return await nativeInvokeRef<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>(
        'shield:update-filter-lists'
      );
    }
    return { ok: true, totalRules: 0, lists: [] };
  },
  async listSessions(): Promise<SessionSnapshot[]> {
    getAetherAPI();
    if (nativeInvokeRef) {
      try {
        const res = await nativeInvokeRef<SessionSnapshot[]>('sessions:list');
        if (Array.isArray(res)) return res;
      } catch {
        // fallback
      }
    }
    return readLocalSessions();
  },
  async saveSession(
    name: string,
    fallbackTabs?: Array<{ url: string; title: string }>
  ): Promise<SessionSnapshot | null> {
    getAetherAPI();
    if (nativeInvokeRef) {
      try {
        return await nativeInvokeRef<SessionSnapshot>('sessions:save', name);
      } catch {
        // fallback
      }
    }
    const created: SessionSnapshot = {
      id: `sess-${Date.now()}`,
      name,
      createdAt: Date.now(),
      tabs: fallbackTabs ?? [],
    };
    writeLocalSessions([created, ...readLocalSessions()]);
    return created;
  },
  async restoreSession(id: string): Promise<void> {
    const api = getAetherAPI();
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>('sessions:restore', id);
      return;
    }
    const found = readLocalSessions().find((s) => s.id === id);
    if (found) {
      for (const tab of found.tabs) {
        await api.tabs.create({ url: tab.url, activate: false });
      }
    }
  },
  async deleteSession(id: string): Promise<void> {
    getAetherAPI();
    if (nativeInvokeRef) {
      await nativeInvokeRef<void>('sessions:delete', id);
      return;
    }
    writeLocalSessions(readLocalSessions().filter((s) => s.id !== id));
  },
};
