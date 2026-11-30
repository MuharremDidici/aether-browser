import path from 'path';
import { app, BrowserWindow, session } from 'electron';
import { IPC_EVENTS } from '../shared/ipc';
import type { WindowState } from '../shared/types';
import type { ISecurityManager } from '../shared/security-types';
import { StorageManager } from './storage';
import { DownloadsManager } from './downloads-manager';
import { HibernationEngine } from './hibernation-engine';
import { PerformanceMonitor } from './performance-monitor';
import { TabManager } from './tab-manager';
import { registerIpcHandlers } from './ipc-handlers';
import { createSecurityManager } from './security/index';

// ============================================================================
// Chromium CPU / GPU / Memory Optimization Switches (applied before ready)
// ============================================================================
function applyPerformanceSwitches(): void {
  // GPU-accelerated rasterization & zero-copy compositing to reduce CPU load
  app.commandLine.appendSwitch('enable-gpu-rasterization');
  app.commandLine.appendSwitch('enable-zero-copy');
  app.commandLine.appendSwitch('enable-accelerated-video-decode');

  // Aggressive background tab timer & renderer throttling
  app.commandLine.appendSwitch(
    'enable-features',
    'IntensiveWakeUpThrottling,QuickIntensiveTimerThrottlingAfterLoading,BackForwardCache,UseSkiaRenderer',
  );

  // Trim unused telemetry / background noise
  app.commandLine.appendSwitch('disable-background-networking');
  app.commandLine.appendSwitch('disable-domain-reliability');
  app.commandLine.appendSwitch('disable-component-update');
  app.commandLine.appendSwitch('disable-sync');

  // Cap V8 old-space & disk cache for low RAM footprint
  app.commandLine.appendSwitch('disk-cache-size', String(128 * 1024 * 1024));
}

applyPerformanceSwitches();

// ============================================================================
// Single Instance Lock
// ============================================================================
let mainWindow: BrowserWindow | null = null;
let tabManager: TabManager | null = null;
let hibernationEngine: HibernationEngine | null = null;
let performanceMonitor: PerformanceMonitor | null = null;

const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
} else {
  app.on('second-instance', (_event, argv) => {
    if (mainWindow) {
      if (mainWindow.isMinimized()) mainWindow.restore();
      mainWindow.focus();

      // Open any URL passed via CLI argument
      const urlArg = argv.find((a) => /^https?:\/\//i.test(a));
      if (urlArg && tabManager) {
        tabManager.createTab({ url: urlArg, activate: true });
      }
    }
  });
}

function getWindowState(win: BrowserWindow): WindowState {
  const [width, height] = win.getSize();
  return {
    isMaximized: win.isMaximized(),
    isFullScreen: win.isFullScreen(),
    isFocused: win.isFocused(),
    width,
    height,
  };
}

async function bootstrap(): Promise<void> {
  const userDataPath = app.getPath('userData');
  const storage = new StorageManager(userDataPath);
  const settings = storage.getSettings();

  // Disable hardware acceleration on next launch if Ultra-Eco disabled it
  if (!settings.eco.hardwareAcceleration) {
    app.disableHardwareAcceleration();
  }

  // Initialize Security & Shield Manager (implemented in src/main/security/index.ts)
  const security: ISecurityManager = createSecurityManager({
    userDataPath,
    initialConfig: settings.shield,
  });
  await security.initialize();

  // Enforce strict security on default session as well
  security.attachToSession(session.defaultSession, 'default');

  const win = new BrowserWindow({
    width: 1400,
    height: 900,
    minWidth: 920,
    minHeight: 600,
    frame: false,
    titleBarStyle: 'hidden',
    backgroundColor: '#0b0d12',
    show: false,
    webPreferences: {
      preload: path.join(__dirname, '../preload/index.js'),
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      webSecurity: true,
      allowRunningInsecureContent: false,
      spellcheck: false,
    },
  });
  mainWindow = win;

  const sendToChrome = (channel: string, payload: unknown): void => {
    if (!win.isDestroyed() && !win.webContents.isDestroyed()) {
      win.webContents.send(channel, payload);
    }
  };

  // Prevent chrome window itself from navigating away or opening popups
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  win.webContents.on('will-navigate', (event, url) => {
    const devUrl = process.env['ELECTRON_RENDERER_URL'];
    const allowed =
      (devUrl && url.startsWith(devUrl)) || url.startsWith('file://');
    if (!allowed) {
      event.preventDefault();
    }
  });

  // Downloads Manager
  const downloads = new DownloadsManager(
    (items) => sendToChrome(IPC_EVENTS.DOWNLOADS_UPDATED, items),
    () => storage.getSettings().downloadDirectory || app.getPath('downloads'),
  );
  downloads.attachToSession(session.defaultSession);

  // Tab Manager
  const tabs = new TabManager(win, storage, downloads, security, {
    onTabsUpdated: (list, activeTabId) =>
      sendToChrome(IPC_EVENTS.TABS_UPDATED, { tabs: list, activeTabId }),
    onGroupsUpdated: (groups) =>
      sendToChrome(IPC_EVENTS.GROUPS_UPDATED, groups),
    onWorkspacesUpdated: (workspaces, activeWorkspaceId) =>
      sendToChrome(IPC_EVENTS.WORKSPACES_UPDATED, {
        workspaces,
        activeWorkspaceId,
      }),
    onSplitViewUpdated: (splitView) =>
      sendToChrome(IPC_EVENTS.SPLIT_VIEW_UPDATED, splitView),
    onFindResult: (result) =>
      sendToChrome(IPC_EVENTS.FIND_IN_PAGE_RESULT, result),
    onShortcut: (shortcutId) =>
      sendToChrome(IPC_EVENTS.SHORTCUT_TRIGGERED, shortcutId),
  });
  tabManager = tabs;

  // Hibernation Engine
  const hibernation = new HibernationEngine(settings.eco);
  hibernation.attachHost({
    getTabs: () => tabs.getTabs(),
    getActiveTabId: () => tabs.getActiveTabId(),
    getSplitView: () => tabs.getSplitView(),
    hibernateTab: (tabId) => tabs.hibernateTab(tabId),
    applyEcoPolicyToViews: (policy) => tabs.applyEcoPolicyToViews(policy),
  });
  hibernation.start();
  hibernationEngine = hibernation;

  // Real-Time Performance Monitor
  const perfMonitor = new PerformanceMonitor(
    {
      getTabs: () => tabs.getTabs(),
      getTabProcessMap: () => tabs.getTabProcessMap(),
      updateTabMetrics: (map) => tabs.updateTabMetrics(map),
      getEcoMode: () => hibernation.getPolicy().mode,
      getEstimatedSavings: (hibernatedCount) =>
        hibernation.estimateSavings(
          hibernatedCount,
          security.getShieldStats().totalBlocked,
        ),
    },
    (metrics) => sendToChrome(IPC_EVENTS.METRICS_UPDATED, metrics),
  );
  perfMonitor.start();
  performanceMonitor = perfMonitor;

  // Forward Shield blocked events to renderer
  if (security.onBlockedRequest) {
    security.onBlockedRequest((event) => {
      sendToChrome(IPC_EVENTS.SHIELD_BLOCKED_REQUEST, event);
      sendToChrome(IPC_EVENTS.SHIELD_STATS_UPDATED, security.getShieldStats());
    });
  }

  // Register all validated IPC handlers
  registerIpcHandlers({
    mainWindow: win,
    tabManager: tabs,
    storage,
    downloads,
    hibernation,
    performance: perfMonitor,
    security,
    getWindowState: () => getWindowState(win),
  });

  // Window state events & idle CPU pausing when minimized
  const emitWindowState = () =>
    sendToChrome(IPC_EVENTS.WINDOW_STATE_UPDATED, getWindowState(win));

  win.on('maximize', emitWindowState);
  win.on('unmaximize', emitWindowState);
  win.on('enter-full-screen', emitWindowState);
  win.on('leave-full-screen', emitWindowState);
  win.on('focus', () => {
    perfMonitor.setPaused(false);
    emitWindowState();
  });
  win.on('blur', emitWindowState);
  win.on('minimize', () => {
    perfMonitor.setPaused(true);
  });
  win.on('restore', () => {
    perfMonitor.setPaused(false);
  });

  win.once('ready-to-show', () => {
    win.show();
    tabs.restoreOrCreateInitialTab();
  });

  // Load renderer UI
  const rendererUrl = process.env['ELECTRON_RENDERER_URL'];
  if (rendererUrl) {
    await win.loadURL(rendererUrl);
  } else {
    await win.loadFile(path.join(__dirname, '../renderer/index.html'));
  }

  // Graceful shutdown & session flush
  app.on('before-quit', async () => {
    hibernationEngine?.stop();
    performanceMonitor?.stop();
    tabManager?.dispose();
    await security.dispose();
  });
}

app.whenReady().then(() => {
  void bootstrap();
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') {
    app.quit();
  }
});

app.on('activate', () => {
  if (BrowserWindow.getAllWindows().length === 0) {
    void bootstrap();
  }
});
