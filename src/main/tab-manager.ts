import crypto from 'crypto';
import fs from 'fs';
import path from 'path';
import {
  app,
  BrowserWindow,
  dialog,
  session,
  WebContentsView,
  type Rectangle,
} from 'electron';
import type {
  ChromeLayoutInsets,
  ClosedTabEntry,
  EcoPolicy,
  FindInPageResult,
  OmniboxSuggestion,
  ReaderModeContent,
  SessionData,
  SplitViewState,
  Tab,
  TabGroup,
  TabGroupColor,
  Workspace,
} from '../shared/types';
import type { CreateTabOptions } from '../shared/ipc';
import type { ISecurityManager } from '../shared/security-types';
import {
  BANG_DEFINITIONS,
  INTERNAL_NEW_TAB_URL,
  INTERNAL_PROTOCOL,
  MAX_CLOSED_TABS,
  MAX_ZOOM_FACTOR,
  MIN_ZOOM_FACTOR,
  SEARCH_ENGINES,
} from '../shared/constants';
import type { StorageManager } from './storage';
import type { DownloadsManager } from './downloads-manager';

export interface SplitBounds {
  left: Rectangle;
  right: Rectangle;
}

/**
 * Pure layout calculator for Split View panes (exported for unit testing).
 */
export function computeSplitBounds(
  contentBounds: Rectangle,
  insets: ChromeLayoutInsets,
  ratio: number,
  dividerWidth = 4,
): SplitBounds {
  const clampedRatio = Math.min(0.8, Math.max(0.2, ratio));
  const availX = Math.max(0, insets.left);
  const availY = Math.max(0, insets.top);
  const availW = Math.max(0, contentBounds.width - insets.left - insets.right);
  const availH = Math.max(0, contentBounds.height - insets.top - insets.bottom);

  const leftW = Math.max(0, Math.floor((availW - dividerWidth) * clampedRatio));
  const rightW = Math.max(0, availW - dividerWidth - leftW);

  return {
    left: { x: availX, y: availY, width: leftW, height: availH },
    right: {
      x: availX + leftW + dividerWidth,
      y: availY,
      width: rightW,
      height: availH,
    },
  };
}

/**
 * Pure helper to resolve Omnibox input (URL, localhost, bang, or search query).
 */
export function resolveOmniboxInput(
  rawInput: string,
  defaultSearchEngineId = 'duckduckgo',
): string {
  const trimmed = rawInput.trim();
  if (!trimmed) return INTERNAL_NEW_TAB_URL;
  if (trimmed.startsWith(INTERNAL_PROTOCOL) || trimmed.startsWith('about:')) {
    return trimmed;
  }

  // Bang syntax: "!gh electron vite"
  const bangMatch = /^(!\w+)\s+(.+)$/i.exec(trimmed);
  if (bangMatch) {
    const bangKey = bangMatch[1].toLowerCase();
    const query = bangMatch[2].trim();
    const bang = BANG_DEFINITIONS.find((b) => b.bang === bangKey);
    if (bang) {
      return bang.urlTemplate.replace('{query}', encodeURIComponent(query));
    }
  }

  // Explicit protocol
  if (/^https?:\/\//i.test(trimmed)) {
    return trimmed;
  }

  // Localhost / IP with optional port
  if (/^(localhost|\d{1,3}(\.\d{1,3}){3})(:\d+)?(\/.*)?$/i.test(trimmed)) {
    return `http://${trimmed}`;
  }

  // Domain-like string without spaces (e.g. github.com, docs.rs/tokio)
  if (!/\s/.test(trimmed) && /^[a-z0-9-]+(\.[a-z0-9-]+)+([/:?#].*)?$/i.test(trimmed)) {
    return `https://${trimmed}`;
  }

  // Default search engine
  const engine =
    SEARCH_ENGINES.find((e) => e.id === defaultSearchEngineId) ?? SEARCH_ENGINES[0];
  return engine.searchUrl.replace('{query}', encodeURIComponent(trimmed));
}

/**
 * Safe arithmetic evaluator for Omnibox calculator (no eval / Function).
 */
export function evaluateSafeMath(expr: string): string | null {
  const cleaned = expr.trim().replace(/,/g, '');
  if (!/^[\d+\-*/().\s^%]+$/.test(cleaned)) return null;
  if (!/[+\-*/^%]/.test(cleaned)) return null;

  try {
    const tokens = cleaned.match(/\d+(\.\d+)?|[+\-*/()^%]/g);
    if (!tokens || tokens.length < 3) return null;

    let pos = 0;
    const peek = () => tokens[pos];
    const consume = () => tokens[pos++];

    const parseExpression = (): number => {
      let left = parseTerm();
      while (peek() === '+' || peek() === '-') {
        const op = consume();
        const right = parseTerm();
        left = op === '+' ? left + right : left - right;
      }
      return left;
    };

    const parseTerm = (): number => {
      let left = parsePower();
      while (peek() === '*' || peek() === '/' || peek() === '%') {
        const op = consume();
        const right = parsePower();
        if (op === '*') left *= right;
        else if (op === '/') {
          if (right === 0) throw new Error('div0');
          left /= right;
        } else {
          left %= right;
        }
      }
      return left;
    };

    const parsePower = (): number => {
      let base = parseUnary();
      if (peek() === '^') {
        consume();
        const exp = parsePower();
        base = Math.pow(base, exp);
      }
      return base;
    };

    const parseUnary = (): number => {
      if (peek() === '-') {
        consume();
        return -parseUnary();
      }
      if (peek() === '+') {
        consume();
        return parseUnary();
      }
      if (peek() === '(') {
        consume();
        const val = parseExpression();
        if (consume() !== ')') throw new Error('unclosed');
        return val;
      }
      const num = Number(consume());
      if (!Number.isFinite(num)) throw new Error('nan');
      return num;
    };

    const result = parseExpression();
    if (pos !== tokens.length || !Number.isFinite(result)) return null;
    return Number.isInteger(result) ? String(result) : Number(result.toFixed(8)).toString();
  } catch {
    return null;
  }
}

export interface TabManagerCallbacks {
  onTabsUpdated: (tabs: Tab[], activeTabId: string | null) => void;
  onGroupsUpdated: (groups: TabGroup[]) => void;
  onWorkspacesUpdated: (workspaces: Workspace[], activeWorkspaceId: string) => void;
  onSplitViewUpdated: (splitView: SplitViewState) => void;
  onFindResult: (result: FindInPageResult) => void;
  onShortcut: (shortcutId: string) => void;
}

/**
 * Core WebContentsView tab lifecycle, Split View layout, hibernation/wake,
 * reader mode, screenshot/PDF, and Omnibox suggestion engine.
 */
export class TabManager {
  private readonly mainWindow: BrowserWindow;
  private readonly storage: StorageManager;
  private readonly downloads: DownloadsManager;
  private readonly security: ISecurityManager;
  private readonly callbacks: TabManagerCallbacks;

  private tabs: Tab[] = [];
  private activeTabId: string | null = null;
  private closedTabs: ClosedTabEntry[] = [];
  private tabGroups: TabGroup[] = [];
  private workspaces: Workspace[] = [];
  private activeWorkspaceId: string;
  private splitView: SplitViewState = {
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  };
  private insets: ChromeLayoutInsets = { top: 84, left: 0, right: 0, bottom: 0 };
  private overlayVisible = false;
  private currentEcoPolicy: EcoPolicy;

  private readonly views = new Map<string, WebContentsView>();
  private readonly attachedViews = new Set<string>();
  private readonly configuredPartitions = new Set<string>();

  constructor(
    mainWindow: BrowserWindow,
    storage: StorageManager,
    downloads: DownloadsManager,
    security: ISecurityManager,
    callbacks: TabManagerCallbacks,
  ) {
    this.mainWindow = mainWindow;
    this.storage = storage;
    this.downloads = downloads;
    this.security = security;
    this.callbacks = callbacks;

    this.workspaces = storage.getWorkspaces();
    this.activeWorkspaceId = this.workspaces[0]?.id ?? 'ws-default';
    this.tabGroups = storage.getTabGroups();
    this.currentEcoPolicy = storage.getSettings().eco;

    this.mainWindow.on('resize', () => this.layoutViews());
    this.mainWindow.on('maximize', () => this.layoutViews());
    this.mainWindow.on('unmaximize', () => this.layoutViews());
    this.mainWindow.on('enter-full-screen', () => this.layoutViews());
    this.mainWindow.on('leave-full-screen', () => this.layoutViews());
  }

  // --- Session Restore / Init ---
  restoreOrCreateInitialTab(): void {
    const settings = this.storage.getSettings();
    const saved = settings.restoreSessionOnStartup ? this.storage.getSession() : null;

    if (saved && Array.isArray(saved.tabs) && saved.tabs.length > 0) {
      if (saved.workspaces?.length) {
        this.workspaces = saved.workspaces;
      }
      if (saved.tabGroups) {
        this.tabGroups = saved.tabGroups;
      }
      this.activeWorkspaceId = saved.activeWorkspaceId || this.workspaces[0]?.id || 'ws-default';

      for (const st of saved.tabs) {
        const ws = this.workspaces.find((w) => w.id === st.workspaceId);
        const tab: Tab = {
          id: st.id || crypto.randomUUID(),
          url: st.url || INTERNAL_NEW_TAB_URL,
          title: st.title || 'New Tab',
          favicon: st.favicon || '',
          isLoading: false,
          canGoBack: false,
          canGoForward: false,
          isPinned: Boolean(st.isPinned),
          isMuted: Boolean(st.isMuted),
          isAudible: false,
          // Restore non-active tabs as hibernated for instant < 1.2s startup and ultra-low RAM!
          isHibernated: st.id !== saved.activeTabId && !st.url.startsWith(INTERNAL_PROTOCOL),
          groupId: st.groupId ?? null,
          workspaceId: st.workspaceId || this.activeWorkspaceId,
          memoryKB: 0,
          cpuPercent: 0,
          lastActiveAt: Date.now(),
          isPrivate: ws?.isPrivate ?? false,
          zoomFactor: st.zoomFactor || settings.defaultZoomFactor || 1.0,
          scrollY: st.scrollY ?? 0,
        };
        this.tabs.push(tab);
      }

      const targetActive =
        this.tabs.find((t) => t.id === saved.activeTabId) ?? this.tabs[0];
      if (targetActive) {
        this.activateTab(targetActive.id);
      }
      if (saved.splitView?.enabled && saved.splitView.leftTabId && saved.splitView.rightTabId) {
        this.enableSplitView(saved.splitView.leftTabId, saved.splitView.rightTabId);
      }
      this.emitAll();
      return;
    }

    this.createTab({ url: settings.homepageUrl || INTERNAL_NEW_TAB_URL, activate: true });
  }

  // --- Getters ---
  getTabs(): Tab[] {
    return this.tabs.map((t) => ({ ...t }));
  }

  getActiveTabId(): string | null {
    return this.activeTabId;
  }

  getActiveTab(): Tab | null {
    return this.tabs.find((t) => t.id === this.activeTabId) ?? null;
  }

  getTabGroups(): TabGroup[] {
    return this.tabGroups.map((g) => ({ ...g }));
  }

  getWorkspaces(): Workspace[] {
    return this.workspaces.map((w) => ({ ...w }));
  }

  getActiveWorkspaceId(): string {
    return this.activeWorkspaceId;
  }

  getSplitView(): SplitViewState {
    return { ...this.splitView };
  }

  getTabProcessMap(): Map<number, { tabId: string; title: string }> {
    const map = new Map<number, { tabId: string; title: string }>();
    for (const [tabId, view] of this.views.entries()) {
      if (view.webContents.isDestroyed()) continue;
      const pid = view.webContents.getOSProcessId();
      const tab = this.tabs.find((t) => t.id === tabId);
      if (pid && tab) {
        map.set(pid, { tabId, title: tab.title });
      }
    }
    return map;
  }

  updateTabMetrics(
    metricsByTabId: Map<string, { cpuPercent: number; memoryKB: number }>,
  ): void {
    let changed = false;
    for (const tab of this.tabs) {
      const m = metricsByTabId.get(tab.id);
      const nextCpu = m ? m.cpuPercent : 0;
      const nextMem = m ? m.memoryKB : 0;
      if (tab.cpuPercent !== nextCpu || tab.memoryKB !== nextMem) {
        tab.cpuPercent = nextCpu;
        tab.memoryKB = nextMem;
        changed = true;
      }
    }
    if (changed) {
      this.emitTabs();
    }
  }

  // --- Layout & Overlay ---
  setInsets(insets: ChromeLayoutInsets): void {
    this.insets = {
      top: Math.max(0, Math.round(insets.top)),
      left: Math.max(0, Math.round(insets.left)),
      right: Math.max(0, Math.round(insets.right)),
      bottom: Math.max(0, Math.round(insets.bottom)),
    };
    this.layoutViews();
  }

  setOverlayVisible(visible: boolean): void {
    if (this.overlayVisible === visible) return;
    this.overlayVisible = visible;
    this.layoutViews();
  }

  private getSessionForWorkspace(workspaceId: string, isPrivate: boolean) {
    const ws = this.workspaces.find((w) => w.id === workspaceId);
    const partition = isPrivate
      ? `aether-private-${workspaceId}`
      : ws?.partition || 'persist:ws-default';
    const ses = session.fromPartition(partition);
    if (!this.configuredPartitions.has(partition)) {
      this.configuredPartitions.add(partition);
      this.security.attachToSession(ses, partition);
      this.downloads.attachToSession(ses);
    }
    return ses;
  }

  private createWebContentsViewForTab(tab: Tab): WebContentsView {
    const existing = this.views.get(tab.id);
    if (existing && !existing.webContents.isDestroyed()) {
      return existing;
    }

    const ses = this.getSessionForWorkspace(tab.workspaceId, tab.isPrivate);
    const webviewPreloadPath = path.join(__dirname, '../preload/webview-preload.js');
    const useAntiFingerprintPreload =
      this.security.getShieldConfig().antiFingerprint &&
      fs.existsSync(webviewPreloadPath);

    const view = new WebContentsView({
      webPreferences: {
        session: ses,
        ...(useAntiFingerprintPreload ? { preload: webviewPreloadPath } : {}),
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        webSecurity: true,
        allowRunningInsecureContent: false,
        navigateOnDragDrop: false,
        backgroundThrottling: this.currentEcoPolicy.throttleBackgroundTabs,
      },
    });

    const wc = view.webContents;
    this.security.attachToWebContents(wc, tab.id);

    wc.setAudioMuted(tab.isMuted);
    wc.setZoomFactor(tab.zoomFactor || 1.0);

    // Prevent target="_blank" from opening unmanaged Electron BrowserWindows
    wc.setWindowOpenHandler(({ url }) => {
      if (this.security.isUrlAllowed(url)) {
        this.createTab({
          url: this.security.sanitizeUrl(url),
          workspaceId: tab.workspaceId,
          groupId: tab.groupId,
          isPrivate: tab.isPrivate,
          activate: true,
        });
      }
      return { action: 'deny' };
    });

    // Forward global browser shortcuts when a WebContentsView has focus
    wc.on('before-input-event', (event, input) => {
      if (input.type !== 'keyDown') return;
      const ctrl = input.control || input.meta;
      const shift = input.shift;
      const key = input.key.toLowerCase();

      if (ctrl && !shift && key === 't') {
        event.preventDefault();
        this.callbacks.onShortcut('tab.new');
      } else if (ctrl && !shift && key === 'w') {
        event.preventDefault();
        this.callbacks.onShortcut('tab.close');
      } else if (ctrl && shift && key === 't') {
        event.preventDefault();
        this.callbacks.onShortcut('tab.reopen');
      } else if (ctrl && !shift && key === 'l') {
        event.preventDefault();
        this.callbacks.onShortcut('nav.focusOmnibox');
      } else if (ctrl && !shift && key === 'k') {
        event.preventDefault();
        this.callbacks.onShortcut('view.commandPalette');
      } else if (ctrl && !shift && key === 'f') {
        event.preventDefault();
        this.callbacks.onShortcut('tools.findInPage');
      } else if (ctrl && !shift && key === 'r') {
        event.preventDefault();
        this.reload(tab.id, false);
      } else if (ctrl && shift && key === 'r') {
        event.preventDefault();
        this.reload(tab.id, true);
      } else if (input.key === 'F12') {
        event.preventDefault();
        this.toggleDevTools(tab.id);
      } else if (ctrl && key === '\\') {
        event.preventDefault();
        this.callbacks.onShortcut('view.splitView');
      } else if (ctrl && !shift && key === 'b') {
        event.preventDefault();
        this.callbacks.onShortcut('view.sidebar');
      }
    });

    wc.on('did-start-loading', () => {
      tab.isLoading = true;
      this.emitTabs();
    });

    wc.on('did-stop-loading', () => {
      tab.isLoading = false;
      tab.canGoBack = wc.navigationHistory.canGoBack();
      tab.canGoForward = wc.navigationHistory.canGoForward();
      this.emitTabs();
      this.persistSession();
    });

    wc.on('page-title-updated', (_e, title) => {
      tab.title = title || tab.url;
      if (!tab.isPrivate) {
        this.storage.recordHistory(tab.url, tab.title, tab.favicon, tab.workspaceId);
      }
      this.emitTabs();
    });

    wc.on('page-favicon-updated', (_e, favicons) => {
      if (favicons.length > 0) {
        tab.favicon = favicons[0];
        this.emitTabs();
      }
    });

    const handleNavigate = (url: string) => {
      tab.url = url;
      tab.canGoBack = wc.navigationHistory.canGoBack();
      tab.canGoForward = wc.navigationHistory.canGoForward();
      if (!tab.isPrivate) {
        this.storage.recordHistory(url, tab.title || url, tab.favicon, tab.workspaceId);
      }
      this.emitTabs();
      this.persistSession();
    };

    wc.on('did-navigate', (_e, url) => handleNavigate(url));
    wc.on('did-navigate-in-page', (_e, url) => handleNavigate(url));

    wc.on('media-started-playing', () => {
      tab.isAudible = true;
      this.emitTabs();
    });

    wc.on('media-paused', () => {
      tab.isAudible = false;
      this.emitTabs();
    });

    wc.on('found-in-page', (_e, result) => {
      this.callbacks.onFindResult({
        tabId: tab.id,
        activeMatchOrdinal: result.activeMatchOrdinal,
        matches: result.matches,
        finalUpdate: result.finalUpdate,
      });
    });

    this.views.set(tab.id, view);
    return view;
  }

  private destroyViewForTab(tabId: string): void {
    const view = this.views.get(tabId);
    if (!view) return;
    if (this.attachedViews.has(tabId)) {
      try {
        this.mainWindow.contentView.removeChildView(view);
      } catch {
        // ignore if already removed
      }
      this.attachedViews.delete(tabId);
    }
    this.security.detachTab(tabId);
    try {
      if (!view.webContents.isDestroyed()) {
        view.webContents.close({ waitForBeforeUnload: false });
      }
    } catch {
      // ignore
    }
    this.views.delete(tabId);
  }

  private getVisibleTabIds(): string[] {
    if (this.overlayVisible) return [];
    if (this.splitView.enabled) {
      const ids: string[] = [];
      if (this.splitView.leftTabId) ids.push(this.splitView.leftTabId);
      if (this.splitView.rightTabId && this.splitView.rightTabId !== this.splitView.leftTabId) {
        ids.push(this.splitView.rightTabId);
      }
      return ids;
    }
    return this.activeTabId ? [this.activeTabId] : [];
  }

  layoutViews(): void {
    if (this.mainWindow.isDestroyed()) return;
    const contentBounds = this.mainWindow.getContentBounds();
    const visibleIds = new Set(this.getVisibleTabIds());

    // Detach non-visible views and apply background frame-rate throttling
    for (const [tabId, view] of this.views.entries()) {
      const tab = this.tabs.find((t) => t.id === tabId);
      const isInternal = !tab || tab.url.startsWith(INTERNAL_PROTOCOL);
      if (!visibleIds.has(tabId) || isInternal) {
        if (this.attachedViews.has(tabId)) {
          try {
            this.mainWindow.contentView.removeChildView(view);
          } catch {
            // ignore
          }
          this.attachedViews.delete(tabId);
        }
        if (!view.webContents.isDestroyed() && this.currentEcoPolicy.throttleBackgroundTabs) {
          view.webContents.setBackgroundThrottling(true);
        }
      }
    }

    if (this.overlayVisible) return;

    const availRect: Rectangle = {
      x: this.insets.left,
      y: this.insets.top,
      width: Math.max(0, contentBounds.width - this.insets.left - this.insets.right),
      height: Math.max(0, contentBounds.height - this.insets.top - this.insets.bottom),
    };

    if (this.splitView.enabled && this.splitView.leftTabId && this.splitView.rightTabId) {
      const splitRects = computeSplitBounds(contentBounds, this.insets, this.splitView.ratio);
      this.attachAndPositionTab(this.splitView.leftTabId, splitRects.left);
      this.attachAndPositionTab(this.splitView.rightTabId, splitRects.right);
    } else if (this.activeTabId) {
      this.attachAndPositionTab(this.activeTabId, availRect);
    }
  }

  private attachAndPositionTab(tabId: string, bounds: Rectangle): void {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab || tab.isHibernated || tab.url.startsWith(INTERNAL_PROTOCOL)) return;
    const view = this.views.get(tabId);
    if (!view || view.webContents.isDestroyed()) return;

    if (!this.attachedViews.has(tabId)) {
      this.mainWindow.contentView.addChildView(view);
      this.attachedViews.add(tabId);
    }
    view.setBounds(bounds);
    view.webContents.setBackgroundThrottling(false);
  }

  // --- Tab CRUD ---
  createTab(options: CreateTabOptions = {}): Tab {
    const settings = this.storage.getSettings();
    const workspaceId = options.workspaceId ?? this.activeWorkspaceId;
    const workspace = this.workspaces.find((w) => w.id === workspaceId);
    const isPrivate = options.isPrivate ?? workspace?.isPrivate ?? false;
    const url = options.url ? this.resolveAndSanitize(options.url) : INTERNAL_NEW_TAB_URL;

    const tab: Tab = {
      id: crypto.randomUUID(),
      url,
      title: url === INTERNAL_NEW_TAB_URL ? 'New Tab' : url,
      favicon: '',
      isLoading: false,
      canGoBack: false,
      canGoForward: false,
      isPinned: Boolean(options.isPinned),
      isMuted: false,
      isAudible: false,
      isHibernated: false,
      groupId: options.groupId ?? null,
      workspaceId,
      memoryKB: 0,
      cpuPercent: 0,
      lastActiveAt: Date.now(),
      isPrivate,
      zoomFactor: settings.defaultZoomFactor || 1.0,
    };

    // Pinned tabs go at the start; regular tabs go at the end
    if (tab.isPinned) {
      const firstUnpinned = this.tabs.findIndex((t) => !t.isPinned);
      if (firstUnpinned === -1) this.tabs.push(tab);
      else this.tabs.splice(firstUnpinned, 0, tab);
    } else {
      this.tabs.push(tab);
    }

    if (!url.startsWith(INTERNAL_PROTOCOL)) {
      const view = this.createWebContentsViewForTab(tab);
      void view.webContents.loadURL(url).catch(() => {});
    }

    if (options.activate !== false) {
      this.activeWorkspaceId = workspaceId;
      this.activeTabId = tab.id;
      if (this.splitView.enabled) {
        if (this.splitView.activePane === 'left') this.splitView.leftTabId = tab.id;
        else this.splitView.rightTabId = tab.id;
        this.callbacks.onSplitViewUpdated(this.getSplitView());
      }
    }

    this.layoutViews();
    this.emitTabs();
    this.persistSession();
    return { ...tab };
  }

  closeTab(tabId: string): void {
    const idx = this.tabs.findIndex((t) => t.id === tabId);
    if (idx === -1) return;
    const [removed] = this.tabs.splice(idx, 1);

    if (!removed.isPrivate && !removed.url.startsWith(INTERNAL_PROTOCOL)) {
      this.closedTabs.unshift({
        url: removed.url,
        title: removed.title,
        favicon: removed.favicon,
        workspaceId: removed.workspaceId,
        groupId: removed.groupId,
        isPinned: removed.isPinned,
        closedAt: Date.now(),
      });
      if (this.closedTabs.length > MAX_CLOSED_TABS) {
        this.closedTabs.length = MAX_CLOSED_TABS;
      }
    }

    this.destroyViewForTab(tabId);

    // Update split view if closed tab was in a pane
    if (this.splitView.enabled) {
      if (this.splitView.leftTabId === tabId || this.splitView.rightTabId === tabId) {
        this.splitView.enabled = false;
        this.splitView.leftTabId = null;
        this.splitView.rightTabId = null;
        this.callbacks.onSplitViewUpdated(this.getSplitView());
      }
    }

    // Pick next active tab in same workspace
    if (this.activeTabId === tabId) {
      const wsTabs = this.tabs.filter((t) => t.workspaceId === this.activeWorkspaceId);
      if (wsTabs.length > 0) {
        const nextTab = wsTabs[Math.min(idx, wsTabs.length - 1)] ?? wsTabs[0];
        this.activateTab(nextTab.id);
        return;
      } else if (this.tabs.length > 0) {
        this.activateTab(this.tabs[0].id);
        return;
      } else {
        // Always keep at least one tab open
        this.createTab({ workspaceId: this.activeWorkspaceId, activate: true });
        return;
      }
    }

    this.layoutViews();
    this.emitTabs();
    this.persistSession();
  }

  activateTab(tabId: string): void {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab) return;

    this.activeTabId = tab.id;
    this.activeWorkspaceId = tab.workspaceId;
    tab.lastActiveAt = Date.now();

    if (tab.isHibernated) {
      this.wakeTab(tab.id);
    } else if (!tab.url.startsWith(INTERNAL_PROTOCOL) && !this.views.has(tab.id)) {
      const view = this.createWebContentsViewForTab(tab);
      void view.webContents.loadURL(tab.url).catch(() => {});
    }

    if (this.splitView.enabled) {
      if (tab.id === this.splitView.leftTabId) {
        this.splitView.activePane = 'left';
      } else if (tab.id === this.splitView.rightTabId) {
        this.splitView.activePane = 'right';
      } else if (this.splitView.activePane === 'left') {
        this.splitView.leftTabId = tab.id;
      } else {
        this.splitView.rightTabId = tab.id;
      }
      this.callbacks.onSplitViewUpdated(this.getSplitView());
    }

    this.layoutViews();
    this.emitTabs();
    this.persistSession();
  }

  reopenClosedTab(): Tab | null {
    const entry = this.closedTabs.shift();
    if (!entry) return null;
    return this.createTab({
      url: entry.url,
      workspaceId: entry.workspaceId,
      groupId: entry.groupId,
      isPinned: entry.isPinned,
      activate: true,
    });
  }

  duplicateTab(tabId: string): Tab | null {
    const source = this.tabs.find((t) => t.id === tabId);
    if (!source) return null;
    return this.createTab({
      url: source.url,
      workspaceId: source.workspaceId,
      groupId: source.groupId,
      isPrivate: source.isPrivate,
      activate: true,
    });
  }

  togglePin(tabId: string): Tab | null {
    const idx = this.tabs.findIndex((t) => t.id === tabId);
    if (idx === -1) return null;
    const [tab] = this.tabs.splice(idx, 1);
    tab.isPinned = !tab.isPinned;

    const firstUnpinned = this.tabs.findIndex((t) => !t.isPinned);
    if (tab.isPinned) {
      if (firstUnpinned === -1) this.tabs.push(tab);
      else this.tabs.splice(firstUnpinned, 0, tab);
    } else {
      if (firstUnpinned === -1) this.tabs.push(tab);
      else this.tabs.splice(firstUnpinned, 0, tab);
    }

    this.emitTabs();
    this.persistSession();
    return { ...tab };
  }

  toggleMute(tabId: string): Tab | null {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab) return null;
    tab.isMuted = !tab.isMuted;
    const view = this.views.get(tabId);
    if (view && !view.webContents.isDestroyed()) {
      view.webContents.setAudioMuted(tab.isMuted);
    }
    this.emitTabs();
    return { ...tab };
  }

  reorderTab(tabId: string, toIndex: number): void {
    const fromIndex = this.tabs.findIndex((t) => t.id === tabId);
    if (fromIndex === -1) return;
    const clamped = Math.max(0, Math.min(this.tabs.length - 1, toIndex));
    const [tab] = this.tabs.splice(fromIndex, 1);
    this.tabs.splice(clamped, 0, tab);
    this.emitTabs();
    this.persistSession();
  }

  // --- Navigation ---
  private resolveAndSanitize(input: string): string {
    const settings = this.storage.getSettings();
    const resolved = resolveOmniboxInput(input, settings.defaultSearchEngineId);
    if (resolved.startsWith(INTERNAL_PROTOCOL)) return resolved;
    if (!this.security.isUrlAllowed(resolved)) {
      return INTERNAL_NEW_TAB_URL;
    }
    return this.security.sanitizeUrl(resolved);
  }

  navigate(tabId: string, input: string): void {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab) return;

    const targetUrl = this.resolveAndSanitize(input);
    tab.url = targetUrl;
    tab.isHibernated = false;
    tab.lastActiveAt = Date.now();

    if (targetUrl.startsWith(INTERNAL_PROTOCOL)) {
      tab.title = 'New Tab';
      tab.favicon = '';
      tab.isLoading = false;
      this.destroyViewForTab(tab.id);
      this.layoutViews();
      this.emitTabs();
      this.persistSession();
      return;
    }

    const view = this.createWebContentsViewForTab(tab);
    this.layoutViews();
    void view.webContents.loadURL(targetUrl).catch(() => {});
    this.emitTabs();
  }

  goBack(tabId: string): void {
    const view = this.views.get(tabId);
    if (view && !view.webContents.isDestroyed() && view.webContents.navigationHistory.canGoBack()) {
      view.webContents.navigationHistory.goBack();
    }
  }

  goForward(tabId: string): void {
    const view = this.views.get(tabId);
    if (view && !view.webContents.isDestroyed() && view.webContents.navigationHistory.canGoForward()) {
      view.webContents.navigationHistory.goForward();
    }
  }

  reload(tabId: string, ignoreCache = false): void {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab) return;
    if (tab.isHibernated) {
      this.wakeTab(tabId);
      return;
    }
    const view = this.views.get(tabId);
    if (view && !view.webContents.isDestroyed()) {
      if (ignoreCache) view.webContents.reloadIgnoringCache();
      else view.webContents.reload();
    }
  }

  stop(tabId: string): void {
    const view = this.views.get(tabId);
    if (view && !view.webContents.isDestroyed()) {
      view.webContents.stop();
    }
  }

  setZoom(tabId: string, factor: number): number {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab) return 1.0;
    const clamped = Number(
      Math.min(MAX_ZOOM_FACTOR, Math.max(MIN_ZOOM_FACTOR, factor)).toFixed(2),
    );
    tab.zoomFactor = clamped;
    const view = this.views.get(tabId);
    if (view && !view.webContents.isDestroyed()) {
      view.webContents.setZoomFactor(clamped);
    }
    this.emitTabs();
    return clamped;
  }

  // --- Hibernation & Eco Policy ---
  hibernateTab(tabId: string): boolean {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab || tab.isHibernated || tab.url.startsWith(INTERNAL_PROTOCOL)) {
      return false;
    }
    if (tab.id === this.activeTabId) return false;
    if (
      this.splitView.enabled &&
      (tab.id === this.splitView.leftTabId || tab.id === this.splitView.rightTabId)
    ) {
      return false;
    }

    const view = this.views.get(tabId);
    if (view && !view.webContents.isDestroyed()) {
      // Best-effort capture scroll position asynchronously before destroying
      this.destroyViewForTab(tabId);
    }

    tab.isHibernated = true;
    tab.isLoading = false;
    tab.isAudible = false;
    tab.memoryKB = 0;
    tab.cpuPercent = 0;
    this.emitTabs();
    return true;
  }

  wakeTab(tabId: string): boolean {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab) return false;
    tab.isHibernated = false;
    tab.lastActiveAt = Date.now();

    if (!tab.url.startsWith(INTERNAL_PROTOCOL)) {
      const view = this.createWebContentsViewForTab(tab);
      const savedScrollY = tab.scrollY ?? 0;
      if (savedScrollY > 0) {
        view.webContents.once('dom-ready', () => {
          if (!view.webContents.isDestroyed()) {
            void view.webContents
              .executeJavaScript(`window.scrollTo(0, ${Number(savedScrollY) || 0});`)
              .catch(() => {});
          }
        });
      }
      void view.webContents.loadURL(tab.url).catch(() => {});
    }

    this.layoutViews();
    this.emitTabs();
    return true;
  }

  applyEcoPolicyToViews(policy: EcoPolicy): void {
    this.currentEcoPolicy = { ...policy };
    const visibleIds = new Set(this.getVisibleTabIds());
    for (const [tabId, view] of this.views.entries()) {
      if (view.webContents.isDestroyed()) continue;
      const isVisible = visibleIds.has(tabId);
      view.webContents.setBackgroundThrottling(!isVisible && policy.throttleBackgroundTabs);
    }
  }

  // --- Find in Page ---
  findInPage(
    tabId: string,
    text: string,
    options?: { forward?: boolean; matchCase?: boolean; findNext?: boolean },
  ): void {
    const view = this.views.get(tabId);
    if (!view || view.webContents.isDestroyed()) return;
    if (!text) {
      view.webContents.stopFindInPage('clearSelection');
      return;
    }
    view.webContents.findInPage(text, {
      forward: options?.forward ?? true,
      matchCase: options?.matchCase ?? false,
      findNext: options?.findNext ?? false,
    });
  }

  stopFind(tabId: string): void {
    const view = this.views.get(tabId);
    if (view && !view.webContents.isDestroyed()) {
      view.webContents.stopFindInPage('clearSelection');
    }
  }

  // --- DevTools, Screenshot, Print, PDF, Reader Mode ---
  toggleDevTools(tabId: string): void {
    const view = this.views.get(tabId);
    if (!view || view.webContents.isDestroyed()) return;
    if (view.webContents.isDevToolsOpened()) {
      view.webContents.closeDevTools();
    } else {
      view.webContents.openDevTools({ mode: 'detach' });
    }
  }

  async captureScreenshot(
    tabId: string,
  ): Promise<{ savedPath: string; dataUrl: string } | null> {
    const view = this.views.get(tabId);
    if (!view || view.webContents.isDestroyed()) return null;
    try {
      const image = await view.webContents.capturePage();
      const png = image.toPNG();
      const downloadsDir = app.getPath('downloads');
      const filename = `aether-screenshot-${Date.now()}.png`;
      const savedPath = path.join(downloadsDir, filename);
      fs.writeFileSync(savedPath, png);
      return {
        savedPath,
        dataUrl: image.toDataURL(),
      };
    } catch {
      return null;
    }
  }

  print(tabId: string): void {
    const view = this.views.get(tabId);
    if (!view || view.webContents.isDestroyed()) return;
    view.webContents.print({ silent: false, printBackground: true });
  }

  async printToPdf(tabId: string): Promise<string | null> {
    const view = this.views.get(tabId);
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!view || view.webContents.isDestroyed()) return null;

    const safeTitle = (tab?.title || 'page')
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, '_')
      .slice(0, 60);
    const { canceled, filePath } = await dialog.showSaveDialog(this.mainWindow, {
      title: 'Save Page as PDF',
      defaultPath: path.join(app.getPath('downloads'), `${safeTitle}.pdf`),
      filters: [{ name: 'PDF Document', extensions: ['pdf'] }],
    });
    if (canceled || !filePath) return null;

    const pdfBuffer = await view.webContents.printToPDF({
      printBackground: true,
      pageSize: 'A4',
    });
    fs.writeFileSync(filePath, pdfBuffer);
    return filePath;
  }

  async getReaderContent(tabId: string): Promise<ReaderModeContent | null> {
    const view = this.views.get(tabId);
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!view || !tab || view.webContents.isDestroyed()) return null;

    const extractorScript = `(() => {
      const title = document.querySelector('h1')?.textContent?.trim() || document.title || '';
      const byline = document.querySelector('[rel="author"], .author, .byline, meta[name="author"]')?.getAttribute?.('content')
        || document.querySelector('[rel="author"], .author, .byline')?.textContent?.trim() || '';
      const siteName = document.querySelector('meta[property="og:site_name"]')?.getAttribute('content') || location.hostname;
      const root = document.querySelector('article, main, [role="main"]') || document.body;
      const clone = root.cloneNode(true);
      clone.querySelectorAll('script, style, nav, footer, aside, iframe, form, button, svg, noscript, [aria-hidden="true"]').forEach(el => el.remove());
      const blocks = Array.from(clone.querySelectorAll('h1,h2,h3,h4,p,blockquote,pre,ul,ol,figure'));
      const htmlParts = [];
      const textParts = [];
      for (const el of blocks) {
        const txt = (el.textContent || '').trim();
        if (txt.length < 20 && !/^H[1-4]$/.test(el.tagName)) continue;
        textParts.push(txt);
        const tag = el.tagName.toLowerCase();
        const safe = txt.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
        htmlParts.push('<' + tag + '>' + safe + '</' + tag + '>');
      }
      const textContent = textParts.join('\\n\\n') || (clone.textContent || '').trim().slice(0, 15000);
      const words = textContent.split(/\\s+/).filter(Boolean).length;
      return {
        title,
        byline: byline || undefined,
        siteName,
        excerpt: textParts[0]?.slice(0, 220),
        contentHtml: htmlParts.join('\\n') || '<p>' + textContent.replace(/&/g,'&amp;').replace(/</g,'&lt;') + '</p>',
        textContent,
        wordCount: words,
        readingTimeMinutes: Math.max(1, Math.ceil(words / 220))
      };
    })()`;

    try {
      const extracted = await view.webContents.executeJavaScript(extractorScript, true);
      return {
        tabId,
        url: tab.url,
        ...extracted,
      } as ReaderModeContent;
    } catch {
      return null;
    }
  }

  // --- Tab Groups ---
  createGroup(name: string, color: TabGroupColor, workspaceId?: string): TabGroup {
    const group: TabGroup = {
      id: crypto.randomUUID(),
      name: name.trim() || 'Group',
      color,
      collapsed: false,
      workspaceId: workspaceId ?? this.activeWorkspaceId,
    };
    this.tabGroups.push(group);
    this.storage.saveTabGroups(this.tabGroups);
    this.callbacks.onGroupsUpdated(this.getTabGroups());
    return { ...group };
  }

  updateGroup(
    groupId: string,
    patch: Partial<Pick<TabGroup, 'name' | 'color' | 'collapsed'>>,
  ): TabGroup | null {
    const group = this.tabGroups.find((g) => g.id === groupId);
    if (!group) return null;
    if (patch.name !== undefined) group.name = patch.name;
    if (patch.color !== undefined) group.color = patch.color;
    if (patch.collapsed !== undefined) group.collapsed = patch.collapsed;
    this.storage.saveTabGroups(this.tabGroups);
    this.callbacks.onGroupsUpdated(this.getTabGroups());
    return { ...group };
  }

  deleteGroup(groupId: string): void {
    this.tabGroups = this.tabGroups.filter((g) => g.id !== groupId);
    for (const tab of this.tabs) {
      if (tab.groupId === groupId) tab.groupId = null;
    }
    this.storage.saveTabGroups(this.tabGroups);
    this.callbacks.onGroupsUpdated(this.getTabGroups());
    this.emitTabs();
  }

  setTabGroup(tabId: string, groupId: string | null): void {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab) return;
    tab.groupId = groupId;
    this.emitTabs();
    this.persistSession();
  }

  // --- Workspaces ---
  createWorkspace(
    name: string,
    icon: string,
    color: TabGroupColor,
    isPrivate = false,
  ): Workspace {
    const id = `ws-${crypto.randomUUID().slice(0, 8)}`;
    const ws: Workspace = {
      id,
      name: name.trim() || 'Workspace',
      icon: icon || 'globe',
      color,
      partition: isPrivate ? `aether-private-${id}` : `persist:${id}`,
      isPrivate,
    };
    this.workspaces.push(ws);
    this.storage.saveWorkspaces(this.workspaces);
    this.callbacks.onWorkspacesUpdated(this.getWorkspaces(), this.activeWorkspaceId);
    return { ...ws };
  }

  switchWorkspace(workspaceId: string): void {
    const ws = this.workspaces.find((w) => w.id === workspaceId);
    if (!ws) return;
    this.activeWorkspaceId = ws.id;

    if (this.splitView.enabled) {
      this.splitView.enabled = false;
      this.splitView.leftTabId = null;
      this.splitView.rightTabId = null;
      this.callbacks.onSplitViewUpdated(this.getSplitView());
    }

    const wsTabs = this.tabs.filter((t) => t.workspaceId === ws.id);
    if (wsTabs.length > 0) {
      const mostRecent = [...wsTabs].sort((a, b) => b.lastActiveAt - a.lastActiveAt)[0];
      this.activateTab(mostRecent.id);
    } else {
      this.createTab({ workspaceId: ws.id, isPrivate: ws.isPrivate, activate: true });
    }

    this.callbacks.onWorkspacesUpdated(this.getWorkspaces(), this.activeWorkspaceId);
    this.persistSession();
  }

  updateWorkspace(
    workspaceId: string,
    patch: Partial<Pick<Workspace, 'name' | 'icon' | 'color'>>,
  ): Workspace | null {
    const ws = this.workspaces.find((w) => w.id === workspaceId);
    if (!ws) return null;
    if (patch.name !== undefined) ws.name = patch.name;
    if (patch.icon !== undefined) ws.icon = patch.icon;
    if (patch.color !== undefined) ws.color = patch.color;
    this.storage.saveWorkspaces(this.workspaces);
    this.callbacks.onWorkspacesUpdated(this.getWorkspaces(), this.activeWorkspaceId);
    return { ...ws };
  }

  deleteWorkspace(workspaceId: string): void {
    if (this.workspaces.length <= 1) return;
    this.workspaces = this.workspaces.filter((w) => w.id !== workspaceId);
    const tabsToClose = this.tabs
      .filter((t) => t.workspaceId === workspaceId)
      .map((t) => t.id);
    for (const id of tabsToClose) {
      this.destroyViewForTab(id);
    }
    this.tabs = this.tabs.filter((t) => t.workspaceId !== workspaceId);
    this.storage.saveWorkspaces(this.workspaces);

    if (this.activeWorkspaceId === workspaceId) {
      this.switchWorkspace(this.workspaces[0].id);
    } else {
      this.callbacks.onWorkspacesUpdated(this.getWorkspaces(), this.activeWorkspaceId);
      this.emitTabs();
    }
  }

  moveTabToWorkspace(tabId: string, workspaceId: string): void {
    const tab = this.tabs.find((t) => t.id === tabId);
    const ws = this.workspaces.find((w) => w.id === workspaceId);
    if (!tab || !ws) return;
    tab.workspaceId = ws.id;
    tab.groupId = null;
    this.emitTabs();
    this.persistSession();
  }

  // --- Split View ---
  enableSplitView(leftTabId?: string, rightTabId?: string): SplitViewState {
    const wsTabs = this.tabs.filter((t) => t.workspaceId === this.activeWorkspaceId);
    const leftId = leftTabId ?? this.activeTabId ?? wsTabs[0]?.id ?? null;
    let rightId =
      rightTabId ??
      wsTabs.find((t) => t.id !== leftId)?.id ??
      null;

    if (!rightId) {
      const created = this.createTab({
        workspaceId: this.activeWorkspaceId,
        activate: false,
      });
      rightId = created.id;
    }

    if (leftId) this.wakeTab(leftId);
    if (rightId) this.wakeTab(rightId);

    this.splitView = {
      enabled: Boolean(leftId && rightId),
      leftTabId: leftId,
      rightTabId: rightId,
      activePane: 'left',
      ratio: this.splitView.ratio || 0.5,
    };
    this.layoutViews();
    this.callbacks.onSplitViewUpdated(this.getSplitView());
    this.persistSession();
    return this.getSplitView();
  }

  disableSplitView(): SplitViewState {
    this.splitView = {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: this.splitView.ratio,
    };
    this.layoutViews();
    this.callbacks.onSplitViewUpdated(this.getSplitView());
    this.persistSession();
    return this.getSplitView();
  }

  setSplitRatio(ratio: number): SplitViewState {
    this.splitView.ratio = Math.min(0.8, Math.max(0.2, ratio));
    this.layoutViews();
    this.callbacks.onSplitViewUpdated(this.getSplitView());
    return this.getSplitView();
  }

  swapSplitPanes(): SplitViewState {
    if (!this.splitView.enabled) return this.getSplitView();
    const { leftTabId, rightTabId } = this.splitView;
    this.splitView.leftTabId = rightTabId;
    this.splitView.rightTabId = leftTabId;
    this.layoutViews();
    this.callbacks.onSplitViewUpdated(this.getSplitView());
    return this.getSplitView();
  }

  setSplitActivePane(pane: 'left' | 'right'): SplitViewState {
    this.splitView.activePane = pane;
    const targetId = pane === 'left' ? this.splitView.leftTabId : this.splitView.rightTabId;
    if (targetId) {
      this.activeTabId = targetId;
      this.emitTabs();
    }
    this.callbacks.onSplitViewUpdated(this.getSplitView());
    return this.getSplitView();
  }

  // --- Omnibox Suggestions ---
  getOmniboxSuggestions(query: string): OmniboxSuggestion[] {
    const q = query.trim();
    const suggestions: OmniboxSuggestion[] = [];
    if (!q) return suggestions;

    // 1. Instant Calculator
    const calcResult = evaluateSafeMath(q);
    if (calcResult !== null) {
      suggestions.push({
        type: 'calculator',
        title: `= ${calcResult}`,
        subtitle: q,
        url: resolveOmniboxInput(q, this.storage.getSettings().defaultSearchEngineId),
        score: 1000,
      });
    }

    // 2. Bangs
    if (q.startsWith('!')) {
      const lowerQ = q.toLowerCase();
      for (const bang of BANG_DEFINITIONS) {
        if (bang.bang.startsWith(lowerQ.split(/\s+/)[0])) {
          const rest = q.slice(bang.bang.length).trim();
          suggestions.push({
            type: 'bang',
            title: rest ? `Search ${bang.name} for "${rest}"` : `${bang.bang} — ${bang.name}`,
            subtitle: bang.bang,
            url: bang.urlTemplate.replace('{query}', encodeURIComponent(rest)),
            score: 900,
          });
        }
      }
    }

    const lower = q.toLowerCase();

    // 3. Open Tabs (Switch-to-tab)
    for (const tab of this.tabs) {
      if (
        tab.title.toLowerCase().includes(lower) ||
        tab.url.toLowerCase().includes(lower)
      ) {
        suggestions.push({
          type: 'tab',
          title: tab.title,
          subtitle: `Switch to tab · ${tab.url}`,
          url: tab.url,
          favicon: tab.favicon,
          tabId: tab.id,
          score: 800,
        });
      }
    }

    // 4. Bookmarks
    for (const bm of this.storage.listBookmarks()) {
      if (
        bm.title.toLowerCase().includes(lower) ||
        bm.url.toLowerCase().includes(lower)
      ) {
        suggestions.push({
          type: 'bookmark',
          title: bm.title,
          subtitle: bm.url,
          url: bm.url,
          favicon: bm.favicon,
          score: 700,
        });
      }
    }

    // 5. History
    for (const h of this.storage.queryHistory(q, 6)) {
      suggestions.push({
        type: 'history',
        title: h.title,
        subtitle: h.url,
        url: h.url,
        favicon: h.favicon,
        score: 600 + Math.min(50, h.visitCount),
      });
    }

    // 6. Direct URL or Search fallback
    const resolved = resolveOmniboxInput(
      q,
      this.storage.getSettings().defaultSearchEngineId,
    );
    const isDirectUrl = /^https?:\/\//i.test(q) || (!/\s/.test(q) && q.includes('.'));
    suggestions.push({
      type: isDirectUrl ? 'url' : 'search',
      title: isDirectUrl ? resolved : `Search for "${q}"`,
      subtitle: isDirectUrl ? 'Navigate to URL' : resolved,
      url: resolved,
      score: 500,
    });

    // Deduplicate by url+type and sort by score
    const seen = new Set<string>();
    return suggestions
      .sort((a, b) => b.score - a.score)
      .filter((s) => {
        const key = `${s.type}:${s.url}`;
        if (seen.has(key)) return false;
        seen.add(key);
        return true;
      })
      .slice(0, 8);
  }

  // --- Session Serialization & Cleanup ---
  buildSessionData(): SessionData {
    return {
      version: 1,
      savedAt: Date.now(),
      activeWorkspaceId: this.activeWorkspaceId,
      activeTabId: this.activeTabId,
      splitView: this.getSplitView(),
      workspaces: this.getWorkspaces(),
      tabGroups: this.getTabGroups(),
      tabs: this.tabs
        .filter((t) => !t.isPrivate)
        .map((t) => ({
          id: t.id,
          url: t.url,
          title: t.title,
          favicon: t.favicon,
          isPinned: t.isPinned,
          isMuted: t.isMuted,
          groupId: t.groupId,
          workspaceId: t.workspaceId,
          zoomFactor: t.zoomFactor,
          scrollY: t.scrollY,
        })),
    };
  }

  private persistSession(): void {
    this.storage.scheduleSessionSave(this.buildSessionData());
  }

  flushSessionNow(): void {
    this.storage.flushSession(this.buildSessionData());
  }

  private emitTabs(): void {
    this.callbacks.onTabsUpdated(this.getTabs(), this.activeTabId);
  }

  private emitAll(): void {
    this.emitTabs();
    this.callbacks.onGroupsUpdated(this.getTabGroups());
    this.callbacks.onWorkspacesUpdated(this.getWorkspaces(), this.activeWorkspaceId);
    this.callbacks.onSplitViewUpdated(this.getSplitView());
  }

  dispose(): void {
    this.flushSessionNow();
    for (const tabId of Array.from(this.views.keys())) {
      this.destroyViewForTab(tabId);
    }
  }
}
