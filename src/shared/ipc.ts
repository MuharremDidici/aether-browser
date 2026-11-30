import type {
  Bookmark,
  BrowserSettings,
  BrowserSnapshot,
  ChromeLayoutInsets,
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
} from './types';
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
} from './security-types';

/**
 * Canonical IPC channel names for Aether Browser.
 * Renderer invokes main via `IPC_INVOKE.*`, and main pushes state updates via `IPC_EVENTS.*`.
 */
export const IPC_INVOKE = {
  // Bootstrap & Window
  APP_GET_SNAPSHOT: 'app:get-snapshot',
  WINDOW_MINIMIZE: 'window:minimize',
  WINDOW_MAXIMIZE_TOGGLE: 'window:maximize-toggle',
  WINDOW_CLOSE: 'window:close',
  WINDOW_FULLSCREEN_TOGGLE: 'window:fullscreen-toggle',
  WINDOW_SET_INSETS: 'window:set-insets',
  WINDOW_SET_OVERLAY_VISIBLE: 'window:set-overlay-visible',

  // Tabs
  TAB_CREATE: 'tab:create',
  TAB_CLOSE: 'tab:close',
  TAB_ACTIVATE: 'tab:activate',
  TAB_REOPEN_CLOSED: 'tab:reopen-closed',
  TAB_DUPLICATE: 'tab:duplicate',
  TAB_PIN_TOGGLE: 'tab:pin-toggle',
  TAB_MUTE_TOGGLE: 'tab:mute-toggle',
  TAB_REORDER: 'tab:reorder',
  TAB_NAVIGATE: 'tab:navigate',
  TAB_GO_BACK: 'tab:go-back',
  TAB_GO_FORWARD: 'tab:go-forward',
  TAB_RELOAD: 'tab:reload',
  TAB_STOP: 'tab:stop',
  TAB_SET_ZOOM: 'tab:set-zoom',
  TAB_HIBERNATE: 'tab:hibernate',
  TAB_WAKE: 'tab:wake',
  TAB_HIBERNATE_INACTIVE: 'tab:hibernate-inactive',
  TAB_FIND_IN_PAGE: 'tab:find-in-page',
  TAB_STOP_FIND: 'tab:stop-find',
  TAB_TOGGLE_DEVTOOLS: 'tab:toggle-devtools',
  TAB_CAPTURE_SCREENSHOT: 'tab:capture-screenshot',
  TAB_PRINT: 'tab:print',
  TAB_PRINT_TO_PDF: 'tab:print-to-pdf',
  TAB_GET_READER_CONTENT: 'tab:get-reader-content',
  TAB_SET_GROUP: 'tab:set-group',
  TAB_MOVE_TO_WORKSPACE: 'tab:move-to-workspace',

  // Tab Groups
  GROUP_CREATE: 'group:create',
  GROUP_UPDATE: 'group:update',
  GROUP_DELETE: 'group:delete',

  // Workspaces
  WORKSPACE_CREATE: 'workspace:create',
  WORKSPACE_SWITCH: 'workspace:switch',
  WORKSPACE_UPDATE: 'workspace:update',
  WORKSPACE_DELETE: 'workspace:delete',

  // Split View
  SPLIT_ENABLE: 'split:enable',
  SPLIT_DISABLE: 'split:disable',
  SPLIT_SET_RATIO: 'split:set-ratio',
  SPLIT_SWAP: 'split:swap',
  SPLIT_SET_ACTIVE_PANE: 'split:set-active-pane',

  // Omnibox
  OMNIBOX_SUGGEST: 'omnibox:suggest',

  // Bookmarks
  BOOKMARKS_LIST: 'bookmarks:list',
  BOOKMARKS_ADD: 'bookmarks:add',
  BOOKMARKS_REMOVE: 'bookmarks:remove',
  BOOKMARKS_UPDATE: 'bookmarks:update',
  BOOKMARKS_IS_BOOKMARKED: 'bookmarks:is-bookmarked',
  BOOKMARKS_EXPORT_HTML: 'bookmarks:export-html',
  BOOKMARKS_IMPORT_HTML: 'bookmarks:import-html',

  // History
  HISTORY_QUERY: 'history:query',
  HISTORY_DELETE: 'history:delete',
  HISTORY_CLEAR: 'history:clear',

  // Downloads
  DOWNLOADS_LIST: 'downloads:list',
  DOWNLOADS_PAUSE: 'downloads:pause',
  DOWNLOADS_RESUME: 'downloads:resume',
  DOWNLOADS_CANCEL: 'downloads:cancel',
  DOWNLOADS_OPEN: 'downloads:open',
  DOWNLOADS_SHOW_IN_FOLDER: 'downloads:show-in-folder',
  DOWNLOADS_CLEAR_COMPLETED: 'downloads:clear-completed',

  // Settings & Performance / Eco
  SETTINGS_GET: 'settings:get',
  SETTINGS_UPDATE: 'settings:update',
  PERF_GET_METRICS: 'perf:get-metrics',
  PERF_SET_ECO_MODE: 'perf:set-eco-mode',
  PERF_UPDATE_ECO_POLICY: 'perf:update-eco-policy',

  // Security, Shield & Permissions
  SECURITY_GET_SHIELD_CONFIG: 'security:get-shield-config',
  SECURITY_UPDATE_SHIELD_CONFIG: 'security:update-shield-config',
  SECURITY_TOGGLE_WHITELIST: 'security:toggle-whitelist',
  SECURITY_GET_SHIELD_STATS: 'security:get-shield-stats',
  SECURITY_RESET_SHIELD_STATS: 'security:reset-shield-stats',
  SECURITY_GET_SITE_INFO: 'security:get-site-info',
  SECURITY_GET_PERMISSIONS: 'security:get-permissions',
  SECURITY_SET_PERMISSION: 'security:set-permission',
  SECURITY_CLEAR_PERMISSIONS: 'security:clear-permissions',
  SECURITY_CLEAR_BROWSING_DATA: 'security:clear-browsing-data',
  SECURITY_GET_AUDIT: 'security:get-audit',

  // Password Vault
  VAULT_GET_STATUS: 'vault:get-status',
  VAULT_SETUP: 'vault:setup',
  VAULT_UNLOCK: 'vault:unlock',
  VAULT_LOCK: 'vault:lock',
  VAULT_LIST: 'vault:list',
  VAULT_GET: 'vault:get',
  VAULT_SAVE: 'vault:save',
  VAULT_DELETE: 'vault:delete',
  VAULT_GENERATE_PASSWORD: 'vault:generate-password',
} as const;

export const IPC_EVENTS = {
  TABS_UPDATED: 'event:tabs-updated',
  GROUPS_UPDATED: 'event:groups-updated',
  WORKSPACES_UPDATED: 'event:workspaces-updated',
  SPLIT_VIEW_UPDATED: 'event:split-view-updated',
  WINDOW_STATE_UPDATED: 'event:window-state-updated',
  SETTINGS_UPDATED: 'event:settings-updated',
  METRICS_UPDATED: 'event:metrics-updated',
  DOWNLOADS_UPDATED: 'event:downloads-updated',
  SHIELD_STATS_UPDATED: 'event:shield-stats-updated',
  SHIELD_BLOCKED_REQUEST: 'event:shield-blocked-request',
  FIND_IN_PAGE_RESULT: 'event:find-in-page-result',
  SHORTCUT_TRIGGERED: 'event:shortcut-triggered',
} as const;

export type IpcInvokeChannel = (typeof IPC_INVOKE)[keyof typeof IPC_INVOKE];
export type IpcEventChannel = (typeof IPC_EVENTS)[keyof typeof IPC_EVENTS];

export interface CreateTabOptions {
  url?: string;
  workspaceId?: string;
  groupId?: string | null;
  activate?: boolean;
  isPinned?: boolean;
  isPrivate?: boolean;
}

export interface AetherAPI {
  app: {
    getSnapshot(): Promise<BrowserSnapshot>;
  };
  window: {
    minimize(): Promise<void>;
    toggleMaximize(): Promise<WindowState>;
    close(): Promise<void>;
    toggleFullScreen(): Promise<WindowState>;
    setInsets(insets: ChromeLayoutInsets): Promise<void>;
    setOverlayVisible(visible: boolean): Promise<void>;
  };
  tabs: {
    create(options?: CreateTabOptions): Promise<Tab>;
    close(tabId: string): Promise<void>;
    activate(tabId: string): Promise<void>;
    reopenClosed(): Promise<Tab | null>;
    duplicate(tabId: string): Promise<Tab | null>;
    togglePin(tabId: string): Promise<Tab | null>;
    toggleMute(tabId: string): Promise<Tab | null>;
    reorder(tabId: string, toIndex: number): Promise<void>;
    navigate(tabId: string, input: string): Promise<void>;
    goBack(tabId: string): Promise<void>;
    goForward(tabId: string): Promise<void>;
    reload(tabId: string, ignoreCache?: boolean): Promise<void>;
    stop(tabId: string): Promise<void>;
    setZoom(tabId: string, factor: number): Promise<number>;
    hibernate(tabId: string): Promise<boolean>;
    wake(tabId: string): Promise<boolean>;
    hibernateInactive(): Promise<number>;
    findInPage(tabId: string, text: string, options?: { forward?: boolean; matchCase?: boolean; findNext?: boolean }): Promise<void>;
    stopFind(tabId: string): Promise<void>;
    toggleDevTools(tabId: string): Promise<void>;
    captureScreenshot(tabId: string): Promise<{ savedPath: string; dataUrl: string } | null>;
    print(tabId: string): Promise<void>;
    printToPdf(tabId: string): Promise<string | null>;
    getReaderContent(tabId: string): Promise<ReaderModeContent | null>;
    setGroup(tabId: string, groupId: string | null): Promise<void>;
    moveToWorkspace(tabId: string, workspaceId: string): Promise<void>;
  };
  groups: {
    create(name: string, color: TabGroupColor, workspaceId?: string): Promise<TabGroup>;
    update(groupId: string, patch: Partial<Pick<TabGroup, 'name' | 'color' | 'collapsed'>>): Promise<TabGroup | null>;
    delete(groupId: string): Promise<void>;
  };
  workspaces: {
    create(name: string, icon: string, color: TabGroupColor, isPrivate?: boolean): Promise<Workspace>;
    switch(workspaceId: string): Promise<void>;
    update(workspaceId: string, patch: Partial<Pick<Workspace, 'name' | 'icon' | 'color'>>): Promise<Workspace | null>;
    delete(workspaceId: string): Promise<void>;
  };
  splitView: {
    enable(leftTabId?: string, rightTabId?: string): Promise<SplitViewState>;
    disable(): Promise<SplitViewState>;
    setRatio(ratio: number): Promise<SplitViewState>;
    swap(): Promise<SplitViewState>;
    setActivePane(pane: 'left' | 'right'): Promise<SplitViewState>;
  };
  omnibox: {
    suggest(query: string): Promise<OmniboxSuggestion[]>;
  };
  bookmarks: {
    list(): Promise<Bookmark[]>;
    add(bookmark: Omit<Bookmark, 'id' | 'createdAt'>): Promise<Bookmark>;
    remove(id: string): Promise<boolean>;
    update(id: string, patch: Partial<Pick<Bookmark, 'title' | 'url' | 'folder'>>): Promise<Bookmark | null>;
    isBookmarked(url: string): Promise<boolean>;
    exportHtml(): Promise<string>;
    importHtml(html: string): Promise<number>;
  };
  history: {
    query(search?: string, limit?: number): Promise<HistoryEntry[]>;
    delete(id: string): Promise<boolean>;
    clear(range?: 'hour' | 'day' | 'week' | 'all'): Promise<void>;
  };
  downloads: {
    list(): Promise<DownloadItem[]>;
    pause(id: string): Promise<boolean>;
    resume(id: string): Promise<boolean>;
    cancel(id: string): Promise<boolean>;
    open(id: string): Promise<boolean>;
    showInFolder(id: string): Promise<boolean>;
    clearCompleted(): Promise<void>;
  };
  settings: {
    get(): Promise<BrowserSettings>;
    update(patch: Partial<BrowserSettings>): Promise<BrowserSettings>;
  };
  performance: {
    getMetrics(): Promise<SystemMetrics>;
    setEcoMode(mode: EcoMode): Promise<EcoPolicy>;
    updateEcoPolicy(patch: Partial<EcoPolicy>): Promise<EcoPolicy>;
  };
  security: {
    getShieldConfig(): Promise<ShieldConfig>;
    updateShieldConfig(patch: Partial<ShieldConfig>): Promise<ShieldConfig>;
    toggleWhitelist(origin: string): Promise<boolean>;
    getShieldStats(): Promise<ShieldStats>;
    resetShieldStats(): Promise<void>;
    getSiteInfo(url: string, tabId?: string): Promise<SiteSecurityInfo>;
    getPermissions(origin?: string): Promise<SitePermissionRecord[]>;
    setPermission(origin: string, permission: PermissionType, decision: PermissionDecision): Promise<void>;
    clearPermissions(origin?: string): Promise<void>;
    clearBrowsingData(options: { cookies?: boolean; cache?: boolean; storage?: boolean; partition?: string }): Promise<void>;
    getAudit(): Promise<SecurityAuditSummary>;
  };
  vault: {
    getStatus(): Promise<VaultStatus>;
    setup(masterPassword: string): Promise<boolean>;
    unlock(masterPassword: string): Promise<boolean>;
    lock(): Promise<void>;
    list(origin?: string): Promise<VaultEntrySummary[]>;
    get(id: string): Promise<VaultEntry | null>;
    save(entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string }): Promise<VaultEntrySummary>;
    delete(id: string): Promise<boolean>;
    generatePassword(length?: number, options?: { symbols?: boolean; numbers?: boolean; uppercase?: boolean }): Promise<string>;
  };
  on: {
    tabsUpdated(cb: (payload: { tabs: Tab[]; activeTabId: string | null }) => void): () => void;
    groupsUpdated(cb: (groups: TabGroup[]) => void): () => void;
    workspacesUpdated(cb: (payload: { workspaces: Workspace[]; activeWorkspaceId: string }) => void): () => void;
    splitViewUpdated(cb: (state: SplitViewState) => void): () => void;
    windowStateUpdated(cb: (state: WindowState) => void): () => void;
    settingsUpdated(cb: (settings: BrowserSettings) => void): () => void;
    metricsUpdated(cb: (metrics: SystemMetrics) => void): () => void;
    downloadsUpdated(cb: (downloads: DownloadItem[]) => void): () => void;
    shieldStatsUpdated(cb: (stats: ShieldStats) => void): () => void;
    shieldBlockedRequest(cb: (event: BlockedRequestEvent) => void): () => void;
    findInPageResult(cb: (result: FindInPageResult) => void): () => void;
    shortcutTriggered(cb: (shortcutId: string) => void): () => void;
  };
}
