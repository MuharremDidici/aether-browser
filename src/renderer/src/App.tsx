import React, { Suspense, lazy, useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle, Maximize2, RotateCcw, X } from 'lucide-react';
import { INTERNAL_NEW_TAB_URL, MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import {
  BrowserProvider,
  useAppUpdate,
  useOverlay,
  usePermissionPrompt,
  useSettings,
  useStatusBar,
  useTabs,
  useToast,
} from './store/useBrowserStore';
import { I18nProvider, useI18n } from './i18n';
import { Titlebar } from './components/Titlebar';
import { Toolbar } from './components/Toolbar';
import { BookmarksBar } from './components/BookmarksBar';
import { SplitViewBar } from './components/SplitViewBar';
import { VerticalTabBar } from './components/VerticalTabBar';
import { Sidebar } from './components/Sidebar';
import { TabContextMenu } from './components/TabContextMenu';
import { TranslatePopover } from './components/TranslatePopover';
import { BoostPopover } from './components/BoostPopover';
import { FocusTimerPopover } from './components/FocusTimerPopover';
import { TabSearchPopover } from './components/TabSearchPopover';
import { FindBar } from './components/FindBar';
import { PermissionPromptBanner } from './components/PermissionPromptBanner';
import { UpdateBanner } from './components/UpdateBanner';
import { ReaderOverlay } from './components/ReaderOverlay';
import { ToastContainer } from './components/ToastContainer';
import { SiteInfoPopover } from './components/popovers/SiteInfoPopover';
import { ShieldPopover } from './components/popovers/ShieldPopover';
import { EcoPopover } from './components/popovers/EcoPopover';
import { WorkspacePopover } from './components/popovers/WorkspacePopover';
import { BrowserMenuPopover } from './components/popovers/BrowserMenuPopover';
import { MediaHubPopover } from './components/popovers/MediaHubPopover';
import { PasswordPopover } from './components/popovers/PasswordPopover';
import { ScreenshotPopover } from './components/popovers/ScreenshotPopover';
import { InternalPageRouter } from './components/pages/InternalPageRouter';
import { isInternalUrl } from './utils/format';

const QrCodeModal = lazy(() =>
  import('./components/QrCodeModal').then((m) => ({ default: m.QrCodeModal }))
);
const VisualTabSwitcher = lazy(() =>
  import('./components/VisualTabSwitcher').then((m) => ({ default: m.VisualTabSwitcher }))
);
const ClearDataModal = lazy(() =>
  import('./components/ClearDataModal').then((m) => ({ default: m.ClearDataModal }))
);
const CommandPalette = lazy(() =>
  import('./components/CommandPalette').then((m) => ({ default: m.CommandPalette }))
);

/** Isolated StatusBar pill so link-hover updates never re-render the browser shell. */
const StatusBarPill: React.FC = () => {
  const { statusBarText } = useStatusBar();
  if (!statusBarText) return null;
  return (
    <div
      data-aether-cutout="true"
      className="fixed bottom-1.5 left-1.5 z-40 max-w-[60vw] px-2.5 py-0.5 rounded-md bg-chrome-surface border border-chrome text-[11px] text-chrome-muted truncate pointer-events-none shadow-sm"
    >
      {statusBarText}
    </div>
  );
};

const BrowserShell: React.FC = () => {
  const { api, settings } = useSettings();
  const {
    workspaceTabs,
    activeTab,
    activeTabId,
    splitView,
    windowState,
    bookmarks,
    uncleanShutdown,
    dismissCrashBanner,
    toggleReaderMode,
    openInternalPage,
    refreshBookmarks,
  } = useTabs();
  const {
    sidebarPanel,
    verticalTabsCollapsed,
    activePopover,
    omniboxDropdownOpen,
    commandPaletteOpen,
    findBarOpen,
    clearDataModalOpen,
    zenMode,
    setZenMode,
    visualSwitcherOpen,
    setVisualSwitcherOpen,
    qrModalOpen,
    readerContent,
    tabContextMenu,
    focusOmnibox,
    setActivePopover,
    setCommandPaletteOpen,
    setFindBarOpen,
    setClearDataModalOpen,
    toggleSidebarPanel,
    closeAllOverlays,
    autofillState,
  } = useOverlay();
  const { showToast } = useToast();
  const { currentPrompt, respondPermissionPrompt } = usePermissionPrompt();
  const { updateState, bannerDismissed } = useAppUpdate();
  const { t } = useI18n();

  const lastAutofillStateRef = useRef<typeof autofillState>(null);
  useEffect(() => {
    if (autofillState && autofillState !== lastAutofillStateRef.current) {
      lastAutofillStateRef.current = autofillState;
      if (autofillState.autoFilled) {
        showToast(t('vault.autofilledToast'), 'shield');
      }
    }
  }, [autofillState, showToast, t]);

  const viewportRef = useRef<HTMLDivElement>(null);
  const overlayRegionRef = useRef<HTMLDivElement>(null);
  const toolbarRegionRef = useRef<HTMLDivElement>(null);
  const bookmarksRegionRef = useRef<HTMLDivElement>(null);
  const radiusCacheRef = useRef(new WeakMap<HTMLElement, number>());
  const [gestureHud, setGestureHud] = useState<string | null>(null);
  const gestureRef = useRef<{
    active: boolean;
    startX: number;
    startY: number;
    seq: string;
    suppressContext: boolean;
  }>({ active: false, startX: 0, startY: 0, seq: '', suppressContext: false });

  // Sync exact native WebView2 insets whenever chrome geometry changes
  const syncInsets = useCallback(() => {
    const el = viewportRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const top = Math.round(rect.top);
    const left = Math.round(rect.left);
    const right = Math.max(0, Math.round(window.innerWidth - rect.right));
    const bottom = Math.max(0, Math.round(window.innerHeight - rect.bottom));
    api.window.setInsets({ top, left, right, bottom }).catch(() => {});
  }, [api]);

  useEffect(() => {
    syncInsets();
    const el = viewportRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => syncInsets());
    ro.observe(el);
    window.addEventListener('resize', syncInsets);
    return () => {
      ro.disconnect();
      window.removeEventListener('resize', syncInsets);
    };
  }, [
    syncInsets,
    settings.tabLayout,
    settings.showBookmarksBar,
    settings.compactMode,
    splitView.enabled,
    sidebarPanel,
    verticalTabsCollapsed,
    findBarOpen,
    zenMode,
    uncleanShutdown,
    windowState.isFullScreen,
  ]);

  const hasAnyOverlay =
    activePopover !== 'none' ||
    omniboxDropdownOpen ||
    commandPaletteOpen ||
    findBarOpen ||
    clearDataModalOpen ||
    visualSwitcherOpen ||
    qrModalOpen ||
    readerContent !== null ||
    tabContextMenu !== null;

  // Execute named shortcut actions (from either DOM keydown or native Rust IPC)
  const runShortcut = useCallback(
    async (shortcutId: string) => {
      if (shortcutId.startsWith('tab.select-') || shortcutId.startsWith('tab.index.')) {
        const prefix = shortcutId.startsWith('tab.select-') ? 'tab.select-' : 'tab.index.';
        const n = Number(shortcutId.slice(prefix.length));
        if (n >= 1 && n <= 9) {
          const target =
            n === 9 ? workspaceTabs[workspaceTabs.length - 1] : workspaceTabs[n - 1];
          if (target) await api.tabs.activate(target.id);
        }
        return;
      }

      switch (shortcutId) {
        case 'tab.new':
          await api.tabs.create({ activate: true });
          focusOmnibox();
          break;
        case 'tab.close':
          if (activeTab && !activeTab.isPinned) await api.tabs.close(activeTab.id);
          break;
        case 'tab.reopen': {
          const restored = await api.tabs.reopenClosed();
          if (restored) showToast(`${t('tabs.reopenClosed')}: ${restored.title || restored.url}`, 'info');
          break;
        }
        case 'tab.next': {
          if (workspaceTabs.length < 2 || !activeTabId) break;
          const idx = workspaceTabs.findIndex((tab) => tab.id === activeTabId);
          const next = workspaceTabs[(idx + 1) % workspaceTabs.length];
          if (next) await api.tabs.activate(next.id);
          break;
        }
        case 'tab.prev': {
          if (workspaceTabs.length < 2 || !activeTabId) break;
          const idx = workspaceTabs.findIndex((tab) => tab.id === activeTabId);
          const prev = workspaceTabs[(idx - 1 + workspaceTabs.length) % workspaceTabs.length];
          if (prev) await api.tabs.activate(prev.id);
          break;
        }
        case 'tab.hibernateAll': {
          const count = await api.tabs.hibernateInactive();
          showToast(
            count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'),
            'success'
          );
          break;
        }
        case 'nav.focusOmnibox':
        case 'nav.focus-omnibox':
          focusOmnibox();
          break;
        case 'nav.reload':
          if (activeTabId) await api.tabs.reload(activeTabId, false);
          break;
        case 'nav.hardReload':
          if (activeTabId) await api.tabs.reload(activeTabId, true);
          break;
        case 'nav.back':
          if (activeTabId) await api.tabs.goBack(activeTabId);
          break;
        case 'nav.forward':
          if (activeTabId) await api.tabs.goForward(activeTabId);
          break;
        case 'nav.home':
          if (activeTabId) {
            await api.tabs.navigate(activeTabId, settings.homepageUrl || INTERNAL_NEW_TAB_URL);
          }
          break;
        case 'nav.stop':
          if (activeTabId) await api.tabs.stop(activeTabId);
          break;
        case 'nav.escape':
          if (hasAnyOverlay) {
            closeAllOverlays(activeTabId);
          } else if (currentPrompt) {
            await respondPermissionPrompt('deny', false);
          } else if (activeTab?.isLoading && activeTabId) {
            await api.tabs.stop(activeTabId);
          }
          break;
        case 'view.commandPalette':
          setCommandPaletteOpen(true);
          break;
        case 'view.splitView':
          if (splitView.enabled) {
            await api.splitView.disable();
            showToast(t('split.exit'), 'info');
          } else {
            await api.splitView.enable();
            showToast(t('toolbar.splitView'), 'info');
          }
          break;
        case 'view.sidebar':
          toggleSidebarPanel('bookmarks');
          break;
        case 'view.bookmarksBar':
          await api.settings.update({ showBookmarksBar: !settings.showBookmarksBar });
          break;
        case 'view.verticalTabs':
          await api.settings.update({
            tabLayout: settings.tabLayout === 'vertical' ? 'horizontal' : 'vertical',
          });
          break;
        case 'view.readerMode':
        case 'tools.readerMode':
          await toggleReaderMode();
          break;
        case 'view.zoomIn':
          if (activeTab) {
            const z = Math.min(MAX_ZOOM_FACTOR, Number((activeTab.zoomFactor + 0.1).toFixed(2)));
            await api.tabs.setZoom(activeTab.id, z);
            showToast(`${t('menu.zoom')} ${Math.round(z * 100)}%`, 'info');
          }
          break;
        case 'view.zoomOut':
          if (activeTab) {
            const z = Math.max(MIN_ZOOM_FACTOR, Number((activeTab.zoomFactor - 0.1).toFixed(2)));
            await api.tabs.setZoom(activeTab.id, z);
            showToast(`${t('menu.zoom')} ${Math.round(z * 100)}%`, 'info');
          }
          break;
        case 'view.zoomReset':
          if (activeTabId) {
            await api.tabs.setZoom(activeTabId, 1);
            showToast(`${t('menu.zoom')} 100%`, 'info');
          }
          break;
        case 'window.fullscreen':
          await api.window.toggleFullScreen();
          break;
        case 'app.settings':
        case 'view.settings':
          await openInternalPage('settings');
          break;
        case 'tools.findInPage':
          setFindBarOpen(true);
          break;
        case 'tools.devTools':
          if (activeTabId) await api.tabs.toggleDevTools(activeTabId);
          break;
        case 'tools.downloads':
          await openInternalPage('downloads');
          break;
        case 'tools.history':
          await openInternalPage('history');
          break;
        case 'tools.viewSource':
          if (activeTab && !isInternalUrl(activeTab.url)) {
            await api.tabs.create({ url: `view-source:${activeTab.url}`, activate: true });
          }
          break;
        case 'tools.bookmark': {
          if (!activeTab || isInternalUrl(activeTab.url)) break;
          const existing = bookmarks.find((b) => b.url === activeTab.url);
          if (existing) {
            await api.bookmarks.remove(existing.id);
            showToast(t('toolbar.removeBookmark'), 'info');
          } else {
            await api.bookmarks.add({
              title: activeTab.title || activeTab.url,
              url: activeTab.url,
              favicon: activeTab.favicon,
              folder: 'Bookmarks Bar',
            });
            showToast(t('toolbar.bookmarkPage'), 'success');
          }
          await refreshBookmarks();
          break;
        }
        case 'tools.print':
          if (activeTabId) await api.tabs.print(activeTabId);
          break;
        case 'tools.screenshot':
          setActivePopover('screenshot');
          break;
        case 'privacy.privateTab':
          await api.tabs.create({ isPrivate: true, activate: true });
          focusOmnibox();
          break;
        case 'privacy.shieldPanel':
        case 'security.shieldPopover':
          setActivePopover('shield');
          break;
        case 'tab.search':
          setActivePopover('tab-search');
          break;
        case 'privacy.clear-data':
          setClearDataModalOpen(true);
          break;
        case 'ui.toggle-zen-mode':
          setZenMode(!zenMode);
          break;
        case 'tab.visual-switcher':
          setVisualSwitcherOpen(!visualSwitcherOpen);
          break;
        case 'nav.copy-clean-url':
          if (activeTab && activeTabId) {
            await api.tabs.copyCleanUrl(activeTabId, activeTab.url);
            showToast(t('qr.copiedClean'), 'success');
          }
          break;
      }
    },
    [
      api,
      activeTab,
      activeTabId,
      workspaceTabs,
      splitView.enabled,
      settings.tabLayout,
      settings.showBookmarksBar,
      settings.homepageUrl,
      bookmarks,
      hasAnyOverlay,
      zenMode,
      visualSwitcherOpen,
      focusOmnibox,
      setActivePopover,
      setCommandPaletteOpen,
      setFindBarOpen,
      setClearDataModalOpen,
      setZenMode,
      setVisualSwitcherOpen,
      toggleSidebarPanel,
      toggleReaderMode,
      openInternalPage,
      refreshBookmarks,
      closeAllOverlays,
      currentPrompt,
      respondPermissionPrompt,
      showToast,
      t,
    ]
  );

  // Subscribe to shortcuts forwarded by native Rust WebView2
  useEffect(() => {
    return api.on.shortcutTriggered((shortcutId) => {
      runShortcut(shortcutId);
    });
  }, [api, runShortcut]);

  // Global keyboard listener inside renderer chrome (collision-free)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      if (e.key === 'F5') {
        e.preventDefault();
        runShortcut(ctrl ? 'nav.hardReload' : 'nav.reload');
        return;
      }
      if (e.key === 'F6') {
        e.preventDefault();
        runShortcut('nav.focusOmnibox');
        return;
      }
      if (e.key === 'F11') {
        e.preventDefault();
        runShortcut('window.fullscreen');
        return;
      }
      if (e.key === 'F12') {
        e.preventDefault();
        runShortcut('tools.devTools');
        return;
      }
      if (e.key === 'Escape') {
        if (hasAnyOverlay) {
          e.preventDefault();
          closeAllOverlays(activeTabId);
        } else if (activeTab?.isLoading) {
          e.preventDefault();
          runShortcut('nav.stop');
        }
        return;
      }
      if (e.altKey && !ctrl) {
        if (e.key === 'ArrowLeft') {
          e.preventDefault();
          runShortcut('nav.back');
          return;
        }
        if (e.key === 'ArrowRight') {
          e.preventDefault();
          runShortcut('nav.forward');
          return;
        }
        if (e.key === 'Home') {
          e.preventDefault();
          runShortcut('nav.home');
          return;
        }
        if (key === 'd') {
          e.preventDefault();
          runShortcut('nav.focusOmnibox');
          return;
        }
        if (key === 'z') {
          e.preventDefault();
          runShortcut('ui.toggle-zen-mode');
          return;
        }
      }
      if (!ctrl) return;

      if (e.key === 'F4' || key === 'w') {
        e.preventDefault();
        runShortcut('tab.close');
      } else if (key === 'c' && e.shiftKey) {
        e.preventDefault();
        runShortcut('nav.copy-clean-url');
      } else if (key === 'e' && e.shiftKey) {
        e.preventDefault();
        runShortcut('tab.hibernateAll');
      } else if (key === 'y' && e.shiftKey) {
        e.preventDefault();
        runShortcut('tab.visual-switcher');
      } else if (key === 's' && e.shiftKey) {
        e.preventDefault();
        runShortcut('tools.screenshot');
      } else if (key === 'u' && e.shiftKey) {
        e.preventDefault();
        runShortcut('privacy.shieldPanel');
      } else if (key === 't' && !e.shiftKey) {
        e.preventDefault();
        runShortcut('tab.new');
      } else if (key === 't' && e.shiftKey) {
        e.preventDefault();
        runShortcut('tab.reopen');
      } else if (key === 'l') {
        e.preventDefault();
        runShortcut('nav.focusOmnibox');
      } else if (key === 'k' || (key === 'p' && e.shiftKey)) {
        e.preventDefault();
        runShortcut('view.commandPalette');
      } else if (key === 'p' && !e.shiftKey) {
        e.preventDefault();
        runShortcut('tools.print');
      } else if (key === 'u' && !e.shiftKey) {
        e.preventDefault();
        runShortcut('tools.viewSource');
      } else if (key === 'i' && e.shiftKey) {
        e.preventDefault();
        runShortcut('tools.devTools');
      } else if (key === 'f') {
        e.preventDefault();
        runShortcut('tools.findInPage');
      } else if (e.key === 'Tab') {
        e.preventDefault();
        runShortcut(e.shiftKey ? 'tab.prev' : 'tab.next');
      } else if (key === 'h') {
        e.preventDefault();
        runShortcut('tools.history');
      } else if (key === 'j') {
        e.preventDefault();
        runShortcut('tools.downloads');
      } else if (key === 'd') {
        e.preventDefault();
        runShortcut('tools.bookmark');
      } else if (key === ',') {
        e.preventDefault();
        runShortcut('app.settings');
      } else if (e.key === '\\') {
        e.preventDefault();
        runShortcut('view.splitView');
      } else if (key === 'b' && e.shiftKey) {
        e.preventDefault();
        runShortcut('view.bookmarksBar');
      } else if (key === 'b' && !e.shiftKey) {
        e.preventDefault();
        runShortcut('view.sidebar');
      } else if (key === 'a' && e.shiftKey) {
        e.preventDefault();
        runShortcut('tab.search');
      } else if (e.key === 'Delete' && e.shiftKey) {
        e.preventDefault();
        runShortcut('privacy.clear-data');
      } else if (key === 'v' && e.shiftKey) {
        e.preventDefault();
        runShortcut('view.verticalTabs');
      } else if (key === 'n' && e.shiftKey) {
        e.preventDefault();
        runShortcut('privacy.privateTab');
      } else if (key === 'r' && e.altKey) {
        e.preventDefault();
        runShortcut('view.readerMode');
      } else if (key === 'r' && e.shiftKey) {
        e.preventDefault();
        runShortcut('nav.hardReload');
      } else if (key === 'r' && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        runShortcut('nav.reload');
      } else if (e.key === '=' || e.key === '+') {
        e.preventDefault();
        runShortcut('view.zoomIn');
      } else if (e.key === '-') {
        e.preventDefault();
        runShortcut('view.zoomOut');
      } else if (e.key === '0') {
        e.preventDefault();
        runShortcut('view.zoomReset');
      } else if (/^[1-9]$/.test(e.key)) {
        e.preventDefault();
        runShortcut(`tab.select-${e.key}`);
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [hasAnyOverlay, activeTab?.isLoading, activeTabId, runShortcut, closeAllOverlays]);

  // Optional Mouse Gestures (right-click drag when enabled in Settings)
  useEffect(() => {
    if (!settings.mouseGesturesEnabled) {
      setGestureHud(null);
      return;
    }

    const THRESHOLD = 48;
    const labelForSeq = (seq: string): string | null => {
      if (seq === 'L') return t('gestures.back');
      if (seq === 'R') return t('gestures.forward');
      if (seq === 'U') return t('gestures.newTab');
      if (seq === 'DR') return t('gestures.closeTab');
      return null;
    };

    const onMouseDown = (e: MouseEvent) => {
      if (e.button !== 2) return;
      gestureRef.current = {
        active: true,
        startX: e.clientX,
        startY: e.clientY,
        seq: '',
        suppressContext: false,
      };
    };

    const onMouseMove = (e: MouseEvent) => {
      const g = gestureRef.current;
      if (!g.active) return;
      const dx = e.clientX - g.startX;
      const dy = e.clientY - g.startY;
      if (Math.hypot(dx, dy) < THRESHOLD) return;

      const dir =
        Math.abs(dx) >= Math.abs(dy) ? (dx > 0 ? 'R' : 'L') : dy > 0 ? 'D' : 'U';
      if (!g.seq.endsWith(dir) && g.seq.length < 2) {
        g.seq += dir;
        g.suppressContext = true;
      }
      g.startX = e.clientX;
      g.startY = e.clientY;
      const lbl = labelForSeq(g.seq);
      setGestureHud(lbl ?? g.seq);
    };

    const onMouseUp = (e: MouseEvent) => {
      if (e.button !== 2) return;
      const g = gestureRef.current;
      if (!g.active) return;
      g.active = false;
      const seq = g.seq;
      setGestureHud(null);

      if (seq === 'L') runShortcut('nav.back');
      else if (seq === 'R') runShortcut('nav.forward');
      else if (seq === 'U') runShortcut('tab.new');
      else if (seq === 'DR') runShortcut('tab.close');
    };

    const onContextMenu = (e: MouseEvent) => {
      if (gestureRef.current.suppressContext) {
        e.preventDefault();
        gestureRef.current.suppressContext = false;
      }
    };

    window.addEventListener('mousedown', onMouseDown);
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', onMouseUp);
    window.addEventListener('contextmenu', onContextMenu);
    return () => {
      window.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', onMouseUp);
      window.removeEventListener('contextmenu', onContextMenu);
    };
  }, [settings.mouseGesturesEnabled, runShortcut, t]);

  const handleRestoreCrash = async () => {
    try {
      const res = await api.sessions.restoreCrash();
      showToast(t('crash.restoredToast', { count: res.restoredCount ?? 0 }), 'success');
    } catch {
      showToast(t('crash.title'), 'error');
    } finally {
      dismissCrashBanner();
    }
  };

  const showInternalPage = !activeTab || isInternalUrl(activeTab.url);
  const isFullScreen = windowState.isFullScreen;
  const hideChrome = isFullScreen;
  const edgeToEdge = isFullScreen || zenMode;

  // Live zero-freeze WebView2 cutout sync: scoped to overlay/toast/status/bookmarks regions
  // (never observing document.body) and caches borderRadius per element to avoid style recalcs.
  const lastCutoutSigRef = useRef<string>('');
  const hasActiveFloatingUi =
    activePopover !== 'none' ||
    omniboxDropdownOpen ||
    commandPaletteOpen ||
    clearDataModalOpen ||
    visualSwitcherOpen ||
    qrModalOpen ||
    tabContextMenu !== null ||
    currentPrompt !== null ||
    (!bannerDismissed &&
      (updateState.status === 'available' ||
        updateState.status === 'downloading' ||
        updateState.status === 'ready')) ||
    gestureHud !== null;

  useEffect(() => {
    if (showInternalPage || readerContent !== null) {
      if (lastCutoutSigRef.current !== 'empty') {
        lastCutoutSigRef.current = 'empty';
        api.window.setOverlayCutouts([], false).catch(() => {});
      }
      return;
    }

    let rafId = 0;
    const observedCutouts = new Set<HTMLElement>();
    const ro =
      typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => scheduleSync()) : null;

    const collectCutoutNodes = (): HTMLElement[] => {
      const nodes: HTMLElement[] = [];
      const regions: Array<HTMLDivElement | null> = [
        overlayRegionRef.current,
        settings.showBookmarksBar ? bookmarksRegionRef.current : null,
        omniboxDropdownOpen ? toolbarRegionRef.current : null,
      ];
      for (const region of regions) {
        if (!region) continue;
        region.querySelectorAll<HTMLElement>('[data-aether-cutout="true"]').forEach((el) => {
          nodes.push(el);
        });
      }
      return nodes;
    };

    const syncCutouts = () => {
      rafId = 0;
      const nodes = collectCutoutNodes();
      const activeSet = new Set<HTMLElement>(nodes);

      if (ro) {
        for (const prevEl of observedCutouts) {
          if (!activeSet.has(prevEl)) {
            ro.unobserve(prevEl);
            observedCutouts.delete(prevEl);
          }
        }
        for (const el of nodes) {
          if (!observedCutouts.has(el)) {
            ro.observe(el);
            observedCutouts.add(el);
          }
        }
      }

      const rects: Array<{ x: number; y: number; width: number; height: number; radius: number }> =
        [];
      let interactive = false;

      for (const el of nodes) {
        const r = el.getBoundingClientRect();
        if (r.width <= 0 || r.height <= 0) continue;
        let radius = radiusCacheRef.current.get(el);
        if (radius === undefined) {
          radius = Math.round(
            parseFloat(window.getComputedStyle(el).borderTopLeftRadius || '0') || 0
          );
          radiusCacheRef.current.set(el, radius);
        }
        rects.push({
          x: Math.round(r.left),
          y: Math.round(r.top),
          width: Math.round(r.width),
          height: Math.round(r.height),
          radius,
        });
        if (el.dataset.cutoutInteractive === 'true') {
          interactive = true;
        }
      }

      const sig =
        rects.length === 0
          ? 'empty'
          : `${rects.map((c) => `${c.x},${c.y},${c.width},${c.height},${c.radius}`).join('|')}#${interactive ? 1 : 0}`;

      if (sig !== lastCutoutSigRef.current) {
        lastCutoutSigRef.current = sig;
        api.window.setOverlayCutouts(rects, interactive).catch(() => {});
      }
    };

    function scheduleSync() {
      if (!rafId) {
        rafId = window.requestAnimationFrame(syncCutouts);
      }
    }

    scheduleSync();

    const mo = new MutationObserver(scheduleSync);
    if (overlayRegionRef.current) {
      mo.observe(
        overlayRegionRef.current,
        hasActiveFloatingUi
          ? {
              childList: true,
              subtree: true,
              attributes: true,
              attributeFilter: ['style', 'class', 'data-aether-cutout', 'data-cutout-interactive'],
            }
          : {
              childList: true,
              subtree: true,
            }
      );
    }
    if (settings.showBookmarksBar && bookmarksRegionRef.current) {
      mo.observe(bookmarksRegionRef.current, { childList: true, subtree: true });
    }
    if (omniboxDropdownOpen && toolbarRegionRef.current) {
      mo.observe(toolbarRegionRef.current, { childList: true, subtree: true });
    }

    window.addEventListener('resize', scheduleSync);
    return () => {
      if (rafId) window.cancelAnimationFrame(rafId);
      mo.disconnect();
      ro?.disconnect();
      observedCutouts.clear();
      window.removeEventListener('resize', scheduleSync);
    };
  }, [
    api,
    showInternalPage,
    readerContent,
    hasActiveFloatingUi,
    omniboxDropdownOpen,
    settings.showBookmarksBar,
  ]);

  return (
    <div
      className={`unified-frame flex flex-col w-full h-full text-chrome overflow-hidden ${
        settings.compactMode ? 'compact-mode' : ''
      }`}
    >
      {/* True Edge-to-Edge Fullscreen hides ALL chrome; Zen Mode shows 28px strip; Normal shows full chrome */}
      {!hideChrome &&
        (zenMode ? (
          <div
            onMouseDown={(e) => {
              if (e.button !== 0) return;
              const target = e.target as HTMLElement | null;
              if (target?.closest('button, .app-no-drag')) return;
              if (e.detail >= 2) {
                e.preventDefault();
                api.window.toggleMaximize();
                return;
              }
              const startX = e.clientX;
              const startY = e.clientY;
              const cleanup = () => {
                window.removeEventListener('mousemove', onMove);
                window.removeEventListener('mouseup', cleanup);
                window.removeEventListener('blur', cleanup);
              };
              const onMove = (ev: MouseEvent) => {
                if ((ev.buttons & 1) !== 1) {
                  cleanup();
                  return;
                }
                if (Math.hypot(ev.clientX - startX, ev.clientY - startY) >= 4) {
                  cleanup();
                  api.window.startDrag();
                }
              };
              window.addEventListener('mousemove', onMove);
              window.addEventListener('mouseup', cleanup);
              window.addEventListener('blur', cleanup);
            }}
            className="app-drag flex items-center justify-between h-7 px-3 bg-chrome-bg border-b border-chrome text-[11px] shrink-0 select-none"
          >
            <span className="truncate text-chrome-muted max-w-[60vw]">
              {activeTab?.title || activeTab?.url || 'Aether'}
            </span>
            <button
              type="button"
              onClick={() => setZenMode(false)}
              className="app-no-drag flex items-center gap-1 px-2 py-0.5 rounded-md bg-chrome-surface border border-chrome text-chrome hover:border-accent text-[10px] font-medium"
            >
              <Maximize2 className="w-3 h-3 text-accent" />
              {t('zen.exit')} (Alt+Z)
            </button>
          </div>
        ) : (
          <>
            <Titlebar />
            <div ref={toolbarRegionRef} className="contents">
              <Toolbar />
            </div>
            {settings.showBookmarksBar && (
              <div ref={bookmarksRegionRef} className="contents">
                <BookmarksBar />
              </div>
            )}
            <SplitViewBar />
            <FindBar />
          </>
        ))}

      {/* Non-Intrusive Crash Recovery Banner */}
      {!edgeToEdge && uncleanShutdown && (
        <div className="flex items-center justify-between gap-3 px-3 py-1.5 text-[var(--aether-warning-fg)] bg-[var(--aether-warning-bg)] border-b border-amber-500/35 text-[12px] shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <AlertTriangle className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
            <span className="font-semibold text-[var(--aether-warning-fg)] truncate">{t('crash.title')}</span>
            <span className="hidden md:inline text-chrome-muted truncate">{t('crash.desc')}</span>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={handleRestoreCrash}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-accent text-white text-[11px] font-semibold hover:opacity-90"
            >
              <RotateCcw className="w-3 h-3" />
              {t('crash.restoreBtn')}
            </button>
            <button
              type="button"
              onClick={dismissCrashBanner}
              aria-label={t('crash.dismissBtn')}
              className="p-1 rounded-lg text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      )}

      {/* Main Content Area: Vertical Tab Bar + Architectural Inset Viewport + Right Sidebar/Apps Rail */}
      <div className="flex flex-1 min-h-0 overflow-hidden">
        {!edgeToEdge && settings.tabLayout === 'vertical' && <VerticalTabBar />}

        {/* Architectural Inset Shell (p-0 in Fullscreen/Zen; ResizeObserver syncs exact WebView2 bounds!) */}
        <div className={`flex-1 min-w-0 h-full flex ${edgeToEdge ? 'p-0' : 'p-1.5'}`}>
          <main
            ref={viewportRef}
            className={`relative flex-1 min-w-0 h-full overflow-hidden bg-chrome-bg ${
              edgeToEdge ? '' : 'rounded-xl border border-chrome'
            }`}
          >
            {showInternalPage ? (
              <InternalPageRouter url={activeTab?.url ?? 'aether://newtab'} />
            ) : (
              <div className="relative w-full h-full bg-chrome-bg overflow-hidden" />
            )}

            {/* Dynamic-offset Reader View mounted cleanly inside viewport */}
            {readerContent && <ReaderOverlay />}
          </main>
        </div>

        {!edgeToEdge && <Sidebar />}
      </div>

      {/* Conditionally Mounted Overlays, Popovers & Modals (Zero wasted mounts!) */}
      <div ref={overlayRegionRef} className="contents">
        {activePopover === 'site-info' && <SiteInfoPopover />}
        {activePopover === 'shield' && <ShieldPopover />}
        {activePopover === 'eco' && <EcoPopover />}
        {activePopover === 'workspace' && <WorkspacePopover />}
        {activePopover === 'menu' && <BrowserMenuPopover />}
        {activePopover === 'tab-search' && <TabSearchPopover />}
        {activePopover === 'translate' && <TranslatePopover />}
        {activePopover === 'boost' && <BoostPopover />}
        {activePopover === 'focus-timer' && <FocusTimerPopover />}
        {activePopover === 'media' && <MediaHubPopover />}
        {activePopover === 'screenshot' && <ScreenshotPopover />}
        {activePopover === 'password' && <PasswordPopover />}
        <Suspense fallback={null}>
          {qrModalOpen && <QrCodeModal />}
          {visualSwitcherOpen && <VisualTabSwitcher />}
          {clearDataModalOpen && <ClearDataModal />}
          {commandPaletteOpen && <CommandPalette />}
        </Suspense>
        {tabContextMenu && <TabContextMenu />}

        {/* Permission Prompt Card */}
        <PermissionPromptBanner />

        {/* GitHub Releases Auto-Update Card */}
        <UpdateBanner />

        {/* Mouse Gesture HUD */}
        {gestureHud && (
          <div
            data-aether-cutout="true"
            className="surface-popover fixed top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 z-50 px-4 py-2 rounded-2xl bg-chrome-surface border border-accent text-[13px] font-semibold text-chrome pointer-events-none"
          >
            {gestureHud}
          </div>
        )}

        {/* Isolated Bottom-Left Link Hover Status Pill */}
        <StatusBarPill />

        {/* Lightweight Bottom-Right Toast Stack */}
        <ToastContainer />
      </div>
    </div>
  );
};

export const App: React.FC = () => (
  <BrowserProvider>
    <I18nProvider>
      <BrowserShell />
    </I18nProvider>
  </BrowserProvider>
);

export default App;
