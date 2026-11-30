import { contextBridge, ipcRenderer } from 'electron';
import type { IpcRendererEvent } from 'electron';
import { IPC_EVENTS, IPC_INVOKE } from '../shared/ipc';
import type { AetherAPI, IpcEventChannel } from '../shared/ipc';

/**
 * Helper that subscribes to a whitelisted Main -> Renderer event channel
 * without ever exposing the raw Electron `IpcRendererEvent` to the renderer.
 */
function subscribe<T>(channel: IpcEventChannel, cb: (payload: T) => void): () => void {
  const listener = (_event: IpcRendererEvent, payload: T): void => {
    cb(payload);
  };
  ipcRenderer.on(channel, listener);
  return () => {
    ipcRenderer.removeListener(channel, listener);
  };
}

/**
 * Strictly typed, least-privilege API exposed to the Browser Chrome UI
 * via Electron `contextBridge`. Raw `ipcRenderer` is NEVER exposed.
 */
const aetherApi: AetherAPI = {
  app: {
    getSnapshot: () => ipcRenderer.invoke(IPC_INVOKE.APP_GET_SNAPSHOT),
  },

  window: {
    minimize: () => ipcRenderer.invoke(IPC_INVOKE.WINDOW_MINIMIZE),
    toggleMaximize: () => ipcRenderer.invoke(IPC_INVOKE.WINDOW_MAXIMIZE_TOGGLE),
    close: () => ipcRenderer.invoke(IPC_INVOKE.WINDOW_CLOSE),
    toggleFullScreen: () => ipcRenderer.invoke(IPC_INVOKE.WINDOW_FULLSCREEN_TOGGLE),
    setInsets: (insets) => ipcRenderer.invoke(IPC_INVOKE.WINDOW_SET_INSETS, insets),
    setOverlayVisible: (visible) => ipcRenderer.invoke(IPC_INVOKE.WINDOW_SET_OVERLAY_VISIBLE, visible),
  },

  tabs: {
    create: (options) => ipcRenderer.invoke(IPC_INVOKE.TAB_CREATE, options),
    close: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_CLOSE, tabId),
    activate: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_ACTIVATE, tabId),
    reopenClosed: () => ipcRenderer.invoke(IPC_INVOKE.TAB_REOPEN_CLOSED),
    duplicate: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_DUPLICATE, tabId),
    togglePin: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_PIN_TOGGLE, tabId),
    toggleMute: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_MUTE_TOGGLE, tabId),
    reorder: (tabId, toIndex) => ipcRenderer.invoke(IPC_INVOKE.TAB_REORDER, tabId, toIndex),
    navigate: (tabId, input) => ipcRenderer.invoke(IPC_INVOKE.TAB_NAVIGATE, tabId, input),
    goBack: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_GO_BACK, tabId),
    goForward: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_GO_FORWARD, tabId),
    reload: (tabId, ignoreCache) => ipcRenderer.invoke(IPC_INVOKE.TAB_RELOAD, tabId, ignoreCache),
    stop: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_STOP, tabId),
    setZoom: (tabId, factor) => ipcRenderer.invoke(IPC_INVOKE.TAB_SET_ZOOM, tabId, factor),
    hibernate: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_HIBERNATE, tabId),
    wake: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_WAKE, tabId),
    hibernateInactive: () => ipcRenderer.invoke(IPC_INVOKE.TAB_HIBERNATE_INACTIVE),
    findInPage: (tabId, text, options) =>
      ipcRenderer.invoke(IPC_INVOKE.TAB_FIND_IN_PAGE, tabId, text, options),
    stopFind: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_STOP_FIND, tabId),
    toggleDevTools: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_TOGGLE_DEVTOOLS, tabId),
    captureScreenshot: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_CAPTURE_SCREENSHOT, tabId),
    print: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_PRINT, tabId),
    printToPdf: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_PRINT_TO_PDF, tabId),
    getReaderContent: (tabId) => ipcRenderer.invoke(IPC_INVOKE.TAB_GET_READER_CONTENT, tabId),
    setGroup: (tabId, groupId) => ipcRenderer.invoke(IPC_INVOKE.TAB_SET_GROUP, tabId, groupId),
    moveToWorkspace: (tabId, workspaceId) =>
      ipcRenderer.invoke(IPC_INVOKE.TAB_MOVE_TO_WORKSPACE, tabId, workspaceId),
  },

  groups: {
    create: (name, color, workspaceId) =>
      ipcRenderer.invoke(IPC_INVOKE.GROUP_CREATE, name, color, workspaceId),
    update: (groupId, patch) => ipcRenderer.invoke(IPC_INVOKE.GROUP_UPDATE, groupId, patch),
    delete: (groupId) => ipcRenderer.invoke(IPC_INVOKE.GROUP_DELETE, groupId),
  },

  workspaces: {
    create: (name, icon, color, isPrivate) =>
      ipcRenderer.invoke(IPC_INVOKE.WORKSPACE_CREATE, name, icon, color, isPrivate),
    switch: (workspaceId) => ipcRenderer.invoke(IPC_INVOKE.WORKSPACE_SWITCH, workspaceId),
    update: (workspaceId, patch) =>
      ipcRenderer.invoke(IPC_INVOKE.WORKSPACE_UPDATE, workspaceId, patch),
    delete: (workspaceId) => ipcRenderer.invoke(IPC_INVOKE.WORKSPACE_DELETE, workspaceId),
  },

  splitView: {
    enable: (leftTabId, rightTabId) =>
      ipcRenderer.invoke(IPC_INVOKE.SPLIT_ENABLE, leftTabId, rightTabId),
    disable: () => ipcRenderer.invoke(IPC_INVOKE.SPLIT_DISABLE),
    setRatio: (ratio) => ipcRenderer.invoke(IPC_INVOKE.SPLIT_SET_RATIO, ratio),
    swap: () => ipcRenderer.invoke(IPC_INVOKE.SPLIT_SWAP),
    setActivePane: (pane) => ipcRenderer.invoke(IPC_INVOKE.SPLIT_SET_ACTIVE_PANE, pane),
  },

  omnibox: {
    suggest: (query) => ipcRenderer.invoke(IPC_INVOKE.OMNIBOX_SUGGEST, query),
  },

  bookmarks: {
    list: () => ipcRenderer.invoke(IPC_INVOKE.BOOKMARKS_LIST),
    add: (bookmark) => ipcRenderer.invoke(IPC_INVOKE.BOOKMARKS_ADD, bookmark),
    remove: (id) => ipcRenderer.invoke(IPC_INVOKE.BOOKMARKS_REMOVE, id),
    update: (id, patch) => ipcRenderer.invoke(IPC_INVOKE.BOOKMARKS_UPDATE, id, patch),
    isBookmarked: (url) => ipcRenderer.invoke(IPC_INVOKE.BOOKMARKS_IS_BOOKMARKED, url),
    exportHtml: () => ipcRenderer.invoke(IPC_INVOKE.BOOKMARKS_EXPORT_HTML),
    importHtml: (html) => ipcRenderer.invoke(IPC_INVOKE.BOOKMARKS_IMPORT_HTML, html),
  },

  history: {
    query: (search, limit) => ipcRenderer.invoke(IPC_INVOKE.HISTORY_QUERY, search, limit),
    delete: (id) => ipcRenderer.invoke(IPC_INVOKE.HISTORY_DELETE, id),
    clear: (range) => ipcRenderer.invoke(IPC_INVOKE.HISTORY_CLEAR, range),
  },

  downloads: {
    list: () => ipcRenderer.invoke(IPC_INVOKE.DOWNLOADS_LIST),
    pause: (id) => ipcRenderer.invoke(IPC_INVOKE.DOWNLOADS_PAUSE, id),
    resume: (id) => ipcRenderer.invoke(IPC_INVOKE.DOWNLOADS_RESUME, id),
    cancel: (id) => ipcRenderer.invoke(IPC_INVOKE.DOWNLOADS_CANCEL, id),
    open: (id) => ipcRenderer.invoke(IPC_INVOKE.DOWNLOADS_OPEN, id),
    showInFolder: (id) => ipcRenderer.invoke(IPC_INVOKE.DOWNLOADS_SHOW_IN_FOLDER, id),
    clearCompleted: () => ipcRenderer.invoke(IPC_INVOKE.DOWNLOADS_CLEAR_COMPLETED),
  },

  settings: {
    get: () => ipcRenderer.invoke(IPC_INVOKE.SETTINGS_GET),
    update: (patch) => ipcRenderer.invoke(IPC_INVOKE.SETTINGS_UPDATE, patch),
  },

  performance: {
    getMetrics: () => ipcRenderer.invoke(IPC_INVOKE.PERF_GET_METRICS),
    setEcoMode: (mode) => ipcRenderer.invoke(IPC_INVOKE.PERF_SET_ECO_MODE, mode),
    updateEcoPolicy: (patch) => ipcRenderer.invoke(IPC_INVOKE.PERF_UPDATE_ECO_POLICY, patch),
  },

  security: {
    getShieldConfig: () => ipcRenderer.invoke(IPC_INVOKE.SECURITY_GET_SHIELD_CONFIG),
    updateShieldConfig: (patch) =>
      ipcRenderer.invoke(IPC_INVOKE.SECURITY_UPDATE_SHIELD_CONFIG, patch),
    toggleWhitelist: (origin) =>
      ipcRenderer.invoke(IPC_INVOKE.SECURITY_TOGGLE_WHITELIST, origin),
    getShieldStats: () => ipcRenderer.invoke(IPC_INVOKE.SECURITY_GET_SHIELD_STATS),
    resetShieldStats: () => ipcRenderer.invoke(IPC_INVOKE.SECURITY_RESET_SHIELD_STATS),
    getSiteInfo: (url, tabId) =>
      ipcRenderer.invoke(IPC_INVOKE.SECURITY_GET_SITE_INFO, url, tabId),
    getPermissions: (origin) =>
      ipcRenderer.invoke(IPC_INVOKE.SECURITY_GET_PERMISSIONS, origin),
    setPermission: (origin, permission, decision) =>
      ipcRenderer.invoke(IPC_INVOKE.SECURITY_SET_PERMISSION, origin, permission, decision),
    clearPermissions: (origin) =>
      ipcRenderer.invoke(IPC_INVOKE.SECURITY_CLEAR_PERMISSIONS, origin),
    clearBrowsingData: (options) =>
      ipcRenderer.invoke(IPC_INVOKE.SECURITY_CLEAR_BROWSING_DATA, options),
    getAudit: () => ipcRenderer.invoke(IPC_INVOKE.SECURITY_GET_AUDIT),
  },

  vault: {
    getStatus: () => ipcRenderer.invoke(IPC_INVOKE.VAULT_GET_STATUS),
    setup: (masterPassword) => ipcRenderer.invoke(IPC_INVOKE.VAULT_SETUP, masterPassword),
    unlock: (masterPassword) => ipcRenderer.invoke(IPC_INVOKE.VAULT_UNLOCK, masterPassword),
    lock: () => ipcRenderer.invoke(IPC_INVOKE.VAULT_LOCK),
    list: (origin) => ipcRenderer.invoke(IPC_INVOKE.VAULT_LIST, origin),
    get: (id) => ipcRenderer.invoke(IPC_INVOKE.VAULT_GET, id),
    save: (entry) => ipcRenderer.invoke(IPC_INVOKE.VAULT_SAVE, entry),
    delete: (id) => ipcRenderer.invoke(IPC_INVOKE.VAULT_DELETE, id),
    generatePassword: (length, options) =>
      ipcRenderer.invoke(IPC_INVOKE.VAULT_GENERATE_PASSWORD, length, options),
  },

  on: {
    tabsUpdated: (cb) => subscribe(IPC_EVENTS.TABS_UPDATED, cb),
    groupsUpdated: (cb) => subscribe(IPC_EVENTS.GROUPS_UPDATED, cb),
    workspacesUpdated: (cb) => subscribe(IPC_EVENTS.WORKSPACES_UPDATED, cb),
    splitViewUpdated: (cb) => subscribe(IPC_EVENTS.SPLIT_VIEW_UPDATED, cb),
    windowStateUpdated: (cb) => subscribe(IPC_EVENTS.WINDOW_STATE_UPDATED, cb),
    settingsUpdated: (cb) => subscribe(IPC_EVENTS.SETTINGS_UPDATED, cb),
    metricsUpdated: (cb) => subscribe(IPC_EVENTS.METRICS_UPDATED, cb),
    downloadsUpdated: (cb) => subscribe(IPC_EVENTS.DOWNLOADS_UPDATED, cb),
    shieldStatsUpdated: (cb) => subscribe(IPC_EVENTS.SHIELD_STATS_UPDATED, cb),
    shieldBlockedRequest: (cb) => subscribe(IPC_EVENTS.SHIELD_BLOCKED_REQUEST, cb),
    findInPageResult: (cb) => subscribe(IPC_EVENTS.FIND_IN_PAGE_RESULT, cb),
    shortcutTriggered: (cb) => subscribe(IPC_EVENTS.SHORTCUT_TRIGGERED, cb),
  },
};

contextBridge.exposeInMainWorld('aether', Object.freeze(aetherApi));
