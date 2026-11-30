import { ipcMain, type BrowserWindow, type IpcMainInvokeEvent } from 'electron';
import { IPC_EVENTS, IPC_INVOKE, type CreateTabOptions } from '../shared/ipc';
import type {
  Bookmark,
  BrowserSettings,
  BrowserSnapshot,
  ChromeLayoutInsets,
  EcoMode,
  EcoPolicy,
  TabGroup,
  TabGroupColor,
  WindowState,
  Workspace,
} from '../shared/types';
import type {
  ISecurityManager,
  PermissionDecision,
  PermissionType,
  ShieldConfig,
  VaultEntry,
} from '../shared/security-types';
import type { TabManager } from './tab-manager';
import type { StorageManager } from './storage';
import type { DownloadsManager } from './downloads-manager';
import type { HibernationEngine } from './hibernation-engine';
import type { PerformanceMonitor } from './performance-monitor';

export interface IpcDependencies {
  mainWindow: BrowserWindow;
  tabManager: TabManager;
  storage: StorageManager;
  downloads: DownloadsManager;
  hibernation: HibernationEngine;
  performance: PerformanceMonitor;
  security: ISecurityManager;
  getWindowState: () => WindowState;
}

/**
 * Validates that an IPC call originated exclusively from the trusted
 * top-level chrome UI BrowserWindow (never from a web content tab).
 */
export function isTrustedChromeSender(
  event: IpcMainInvokeEvent,
  mainWindow: BrowserWindow,
): boolean {
  if (mainWindow.isDestroyed()) return false;
  if (event.sender.id !== mainWindow.webContents.id) return false;
  if (event.senderFrame && event.senderFrame !== mainWindow.webContents.mainFrame) {
    return false;
  }
  return true;
}

/**
 * Registers all Aether Browser IPC handlers with strict sender validation.
 */
export function registerIpcHandlers(deps: IpcDependencies): void {
  const {
    mainWindow,
    tabManager,
    storage,
    downloads,
    hibernation,
    performance,
    security,
    getWindowState,
  } = deps;

  const handle = <TArgs extends unknown[], TResult>(
    channel: string,
    fn: (...args: TArgs) => TResult | Promise<TResult>,
  ): void => {
    ipcMain.removeHandler(channel);
    ipcMain.handle(channel, (event, ...args: unknown[]) => {
      if (!isTrustedChromeSender(event, mainWindow)) {
        throw new Error(`Unauthorized IPC sender for channel: ${channel}`);
      }
      return fn(...(args as TArgs));
    });
  };

  const sendToChrome = (channel: string, payload: unknown): void => {
    if (!mainWindow.isDestroyed() && !mainWindow.webContents.isDestroyed()) {
      mainWindow.webContents.send(channel, payload);
    }
  };

  // --- Bootstrap & Window ---
  handle(IPC_INVOKE.APP_GET_SNAPSHOT, (): BrowserSnapshot => {
    const activeTab = tabManager.getActiveTab();
    return {
      tabs: tabManager.getTabs(),
      activeTabId: tabManager.getActiveTabId(),
      tabGroups: tabManager.getTabGroups(),
      workspaces: tabManager.getWorkspaces(),
      activeWorkspaceId: tabManager.getActiveWorkspaceId(),
      splitView: tabManager.getSplitView(),
      settings: storage.getSettings(),
      windowState: getWindowState(),
      shieldStats: security.getShieldStats(),
      activeSiteSecurity: activeTab
        ? security.getSiteSecurityInfo(activeTab.url, activeTab.id)
        : undefined,
    };
  });

  handle(IPC_INVOKE.WINDOW_MINIMIZE, () => {
    mainWindow.minimize();
  });

  handle(IPC_INVOKE.WINDOW_MAXIMIZE_TOGGLE, () => {
    if (mainWindow.isMaximized()) mainWindow.unmaximize();
    else mainWindow.maximize();
    return getWindowState();
  });

  handle(IPC_INVOKE.WINDOW_CLOSE, () => {
    mainWindow.close();
  });

  handle(IPC_INVOKE.WINDOW_FULLSCREEN_TOGGLE, () => {
    mainWindow.setFullScreen(!mainWindow.isFullScreen());
    return getWindowState();
  });

  handle(IPC_INVOKE.WINDOW_SET_INSETS, (insets: ChromeLayoutInsets) => {
    tabManager.setInsets(insets);
  });

  handle(IPC_INVOKE.WINDOW_SET_OVERLAY_VISIBLE, (visible: boolean) => {
    tabManager.setOverlayVisible(Boolean(visible));
  });

  // --- Tabs ---
  handle(IPC_INVOKE.TAB_CREATE, (options?: CreateTabOptions) =>
    tabManager.createTab(options),
  );
  handle(IPC_INVOKE.TAB_CLOSE, (tabId: string) => tabManager.closeTab(tabId));
  handle(IPC_INVOKE.TAB_ACTIVATE, (tabId: string) => tabManager.activateTab(tabId));
  handle(IPC_INVOKE.TAB_REOPEN_CLOSED, () => tabManager.reopenClosedTab());
  handle(IPC_INVOKE.TAB_DUPLICATE, (tabId: string) => tabManager.duplicateTab(tabId));
  handle(IPC_INVOKE.TAB_PIN_TOGGLE, (tabId: string) => tabManager.togglePin(tabId));
  handle(IPC_INVOKE.TAB_MUTE_TOGGLE, (tabId: string) => tabManager.toggleMute(tabId));
  handle(IPC_INVOKE.TAB_REORDER, (tabId: string, toIndex: number) =>
    tabManager.reorderTab(tabId, toIndex),
  );
  handle(IPC_INVOKE.TAB_NAVIGATE, (tabId: string, input: string) =>
    tabManager.navigate(tabId, input),
  );
  handle(IPC_INVOKE.TAB_GO_BACK, (tabId: string) => tabManager.goBack(tabId));
  handle(IPC_INVOKE.TAB_GO_FORWARD, (tabId: string) => tabManager.goForward(tabId));
  handle(IPC_INVOKE.TAB_RELOAD, (tabId: string, ignoreCache?: boolean) =>
    tabManager.reload(tabId, ignoreCache),
  );
  handle(IPC_INVOKE.TAB_STOP, (tabId: string) => tabManager.stop(tabId));
  handle(IPC_INVOKE.TAB_SET_ZOOM, (tabId: string, factor: number) =>
    tabManager.setZoom(tabId, factor),
  );
  handle(IPC_INVOKE.TAB_HIBERNATE, (tabId: string) => tabManager.hibernateTab(tabId));
  handle(IPC_INVOKE.TAB_WAKE, (tabId: string) => tabManager.wakeTab(tabId));
  handle(IPC_INVOKE.TAB_HIBERNATE_INACTIVE, () => hibernation.hibernateAllInactive());
  handle(
    IPC_INVOKE.TAB_FIND_IN_PAGE,
    (
      tabId: string,
      text: string,
      options?: { forward?: boolean; matchCase?: boolean; findNext?: boolean },
    ) => tabManager.findInPage(tabId, text, options),
  );
  handle(IPC_INVOKE.TAB_STOP_FIND, (tabId: string) => tabManager.stopFind(tabId));
  handle(IPC_INVOKE.TAB_TOGGLE_DEVTOOLS, (tabId: string) =>
    tabManager.toggleDevTools(tabId),
  );
  handle(IPC_INVOKE.TAB_CAPTURE_SCREENSHOT, (tabId: string) =>
    tabManager.captureScreenshot(tabId),
  );
  handle(IPC_INVOKE.TAB_PRINT, (tabId: string) => tabManager.print(tabId));
  handle(IPC_INVOKE.TAB_PRINT_TO_PDF, (tabId: string) =>
    tabManager.printToPdf(tabId),
  );
  handle(IPC_INVOKE.TAB_GET_READER_CONTENT, (tabId: string) =>
    tabManager.getReaderContent(tabId),
  );
  handle(IPC_INVOKE.TAB_SET_GROUP, (tabId: string, groupId: string | null) =>
    tabManager.setTabGroup(tabId, groupId),
  );
  handle(IPC_INVOKE.TAB_MOVE_TO_WORKSPACE, (tabId: string, workspaceId: string) =>
    tabManager.moveTabToWorkspace(tabId, workspaceId),
  );

  // --- Tab Groups ---
  handle(
    IPC_INVOKE.GROUP_CREATE,
    (name: string, color: TabGroupColor, workspaceId?: string) =>
      tabManager.createGroup(name, color, workspaceId),
  );
  handle(
    IPC_INVOKE.GROUP_UPDATE,
    (
      groupId: string,
      patch: Partial<Pick<TabGroup, 'name' | 'color' | 'collapsed'>>,
    ) => tabManager.updateGroup(groupId, patch),
  );
  handle(IPC_INVOKE.GROUP_DELETE, (groupId: string) =>
    tabManager.deleteGroup(groupId),
  );

  // --- Workspaces ---
  handle(
    IPC_INVOKE.WORKSPACE_CREATE,
    (name: string, icon: string, color: TabGroupColor, isPrivate?: boolean) =>
      tabManager.createWorkspace(name, icon, color, isPrivate),
  );
  handle(IPC_INVOKE.WORKSPACE_SWITCH, (workspaceId: string) =>
    tabManager.switchWorkspace(workspaceId),
  );
  handle(
    IPC_INVOKE.WORKSPACE_UPDATE,
    (workspaceId: string, patch: Partial<Pick<Workspace, 'name' | 'icon' | 'color'>>) =>
      tabManager.updateWorkspace(workspaceId, patch),
  );
  handle(IPC_INVOKE.WORKSPACE_DELETE, (workspaceId: string) =>
    tabManager.deleteWorkspace(workspaceId),
  );

  // --- Split View ---
  handle(IPC_INVOKE.SPLIT_ENABLE, (leftTabId?: string, rightTabId?: string) =>
    tabManager.enableSplitView(leftTabId, rightTabId),
  );
  handle(IPC_INVOKE.SPLIT_DISABLE, () => tabManager.disableSplitView());
  handle(IPC_INVOKE.SPLIT_SET_RATIO, (ratio: number) =>
    tabManager.setSplitRatio(ratio),
  );
  handle(IPC_INVOKE.SPLIT_SWAP, () => tabManager.swapSplitPanes());
  handle(IPC_INVOKE.SPLIT_SET_ACTIVE_PANE, (pane: 'left' | 'right') =>
    tabManager.setSplitActivePane(pane),
  );

  // --- Omnibox ---
  handle(IPC_INVOKE.OMNIBOX_SUGGEST, (query: string) =>
    tabManager.getOmniboxSuggestions(query),
  );

  // --- Bookmarks ---
  handle(IPC_INVOKE.BOOKMARKS_LIST, () => storage.listBookmarks());
  handle(
    IPC_INVOKE.BOOKMARKS_ADD,
    (bookmark: Omit<Bookmark, 'id' | 'createdAt'>) => storage.addBookmark(bookmark),
  );
  handle(IPC_INVOKE.BOOKMARKS_REMOVE, (id: string) => storage.removeBookmark(id));
  handle(
    IPC_INVOKE.BOOKMARKS_UPDATE,
    (id: string, patch: Partial<Pick<Bookmark, 'title' | 'url' | 'folder'>>) =>
      storage.updateBookmark(id, patch),
  );
  handle(IPC_INVOKE.BOOKMARKS_IS_BOOKMARKED, (url: string) =>
    storage.isBookmarked(url),
  );
  handle(IPC_INVOKE.BOOKMARKS_EXPORT_HTML, () => storage.exportBookmarksHtml());
  handle(IPC_INVOKE.BOOKMARKS_IMPORT_HTML, (html: string) =>
    storage.importBookmarksHtml(html),
  );

  // --- History ---
  handle(IPC_INVOKE.HISTORY_QUERY, (search?: string, limit?: number) =>
    storage.queryHistory(search, limit),
  );
  handle(IPC_INVOKE.HISTORY_DELETE, (id: string) =>
    storage.deleteHistoryEntry(id),
  );
  handle(
    IPC_INVOKE.HISTORY_CLEAR,
    (range?: 'hour' | 'day' | 'week' | 'all') => storage.clearHistory(range),
  );

  // --- Downloads ---
  handle(IPC_INVOKE.DOWNLOADS_LIST, () => downloads.list());
  handle(IPC_INVOKE.DOWNLOADS_PAUSE, (id: string) => downloads.pause(id));
  handle(IPC_INVOKE.DOWNLOADS_RESUME, (id: string) => downloads.resume(id));
  handle(IPC_INVOKE.DOWNLOADS_CANCEL, (id: string) => downloads.cancel(id));
  handle(IPC_INVOKE.DOWNLOADS_OPEN, (id: string) => downloads.open(id));
  handle(IPC_INVOKE.DOWNLOADS_SHOW_IN_FOLDER, (id: string) =>
    downloads.showInFolder(id),
  );
  handle(IPC_INVOKE.DOWNLOADS_CLEAR_COMPLETED, () => downloads.clearCompleted());

  // --- Settings & Eco Performance ---
  handle(IPC_INVOKE.SETTINGS_GET, () => storage.getSettings());
  handle(IPC_INVOKE.SETTINGS_UPDATE, (patch: Partial<BrowserSettings>) => {
    const updated = storage.updateSettings(patch);
    if (patch.eco) {
      hibernation.updatePolicy(updated.eco);
    }
    if (patch.shield) {
      security.updateShieldConfig(updated.shield);
    }
    sendToChrome(IPC_EVENTS.SETTINGS_UPDATED, updated);
    return updated;
  });

  handle(IPC_INVOKE.PERF_GET_METRICS, () => performance.getLatestMetrics());
  handle(IPC_INVOKE.PERF_SET_ECO_MODE, (mode: EcoMode) => {
    const policy = hibernation.setEcoMode(mode);
    const updated = storage.updateSettings({ eco: policy });
    sendToChrome(IPC_EVENTS.SETTINGS_UPDATED, updated);
    return policy;
  });
  handle(IPC_INVOKE.PERF_UPDATE_ECO_POLICY, (patch: Partial<EcoPolicy>) => {
    const policy = hibernation.updatePolicy(patch);
    const updated = storage.updateSettings({ eco: policy });
    sendToChrome(IPC_EVENTS.SETTINGS_UPDATED, updated);
    return policy;
  });

  // --- Security, Shield & Permissions ---
  handle(IPC_INVOKE.SECURITY_GET_SHIELD_CONFIG, () => security.getShieldConfig());
  handle(
    IPC_INVOKE.SECURITY_UPDATE_SHIELD_CONFIG,
    (patch: Partial<ShieldConfig>) => {
      const next = security.updateShieldConfig(patch);
      const updated = storage.updateSettings({ shield: next });
      sendToChrome(IPC_EVENTS.SETTINGS_UPDATED, updated);
      return next;
    },
  );
  handle(IPC_INVOKE.SECURITY_TOGGLE_WHITELIST, (origin: string) => {
    const result = security.toggleSiteWhitelist(origin);
    const nextConfig = security.getShieldConfig();
    const updated = storage.updateSettings({ shield: nextConfig });
    sendToChrome(IPC_EVENTS.SETTINGS_UPDATED, updated);
    return result;
  });
  handle(IPC_INVOKE.SECURITY_GET_SHIELD_STATS, () => security.getShieldStats());
  handle(IPC_INVOKE.SECURITY_RESET_SHIELD_STATS, () => {
    security.resetShieldStats();
    sendToChrome(IPC_EVENTS.SHIELD_STATS_UPDATED, security.getShieldStats());
  });
  handle(IPC_INVOKE.SECURITY_GET_SITE_INFO, (url: string, tabId?: string) =>
    security.getSiteSecurityInfo(url, tabId),
  );
  handle(IPC_INVOKE.SECURITY_GET_PERMISSIONS, (origin?: string) =>
    security.getPermissions(origin),
  );
  handle(
    IPC_INVOKE.SECURITY_SET_PERMISSION,
    (origin: string, permission: PermissionType, decision: PermissionDecision) =>
      security.setPermission(origin, permission, decision),
  );
  handle(IPC_INVOKE.SECURITY_CLEAR_PERMISSIONS, (origin?: string) =>
    security.clearPermissions(origin),
  );
  handle(
    IPC_INVOKE.SECURITY_CLEAR_BROWSING_DATA,
    (options: { cookies?: boolean; cache?: boolean; storage?: boolean; partition?: string }) =>
      security.clearBrowsingData(options),
  );
  handle(IPC_INVOKE.SECURITY_GET_AUDIT, () => security.getAuditSummary());

  // --- Password Vault ---
  handle(IPC_INVOKE.VAULT_GET_STATUS, () => security.getVaultStatus());
  handle(IPC_INVOKE.VAULT_SETUP, (masterPassword: string) =>
    security.setupVault(masterPassword),
  );
  handle(IPC_INVOKE.VAULT_UNLOCK, (masterPassword: string) =>
    security.unlockVault(masterPassword),
  );
  handle(IPC_INVOKE.VAULT_LOCK, () => security.lockVault());
  handle(IPC_INVOKE.VAULT_LIST, (origin?: string) =>
    security.listVaultEntries(origin),
  );
  handle(IPC_INVOKE.VAULT_GET, (id: string) => security.getVaultEntry(id));
  handle(
    IPC_INVOKE.VAULT_SAVE,
    (entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string }) =>
      security.saveVaultEntry(entry),
  );
  handle(IPC_INVOKE.VAULT_DELETE, (id: string) => security.deleteVaultEntry(id));
  handle(
    IPC_INVOKE.VAULT_GENERATE_PASSWORD,
    (
      length?: number,
      options?: { symbols?: boolean; numbers?: boolean; uppercase?: boolean },
    ) => security.generatePassword(length, options),
  );
}
