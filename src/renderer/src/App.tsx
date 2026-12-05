import React, { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { AlertTriangle, Maximize2, RotateCcw, X } from 'lucide-react';
import { INTERNAL_NEW_TAB_URL, MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import {
  eventToKeyCombo,
  resolveEffectiveShortcuts,
  type ShortcutActionId,
} from '@shared/shortcuts';
import type { AetherAPI } from '@shared/ipc';
import {
  BrowserProvider,
  useAppUpdate,
  useBookmarks,
  useOmniboxOverlay,
  useOmniboxOverlayDispatch,
  useOverlay,
  usePermissionPrompt,
  useSettings,
  useStatusBar,
  useTabsCore,
  useToast,
  useWindowState,
} from './store/useBrowserStore';
import { I18nProvider, useI18n } from './i18n';
import { Titlebar } from './components/Titlebar';
import { Toolbar } from './components/Toolbar';
import { BookmarksBar } from './components/BookmarksBar';
import { SplitViewBar } from './components/SplitViewBar';
import { VerticalTabBar } from './components/VerticalTabBar';
import { Sidebar } from './components/Sidebar';
import { ToastContainer } from './components/ToastContainer';
import { InternalPageRouter } from './components/pages/InternalPageRouter';
import { isInternalUrl } from './utils/format';

const TabContextMenu = lazy(() =>
  import('./components/TabContextMenu').then((m) => ({ default: m.TabContextMenu }))
);
const TranslatePopover = lazy(() =>
  import('./components/TranslatePopover').then((m) => ({ default: m.TranslatePopover }))
);
const BoostPopover = lazy(() =>
  import('./components/BoostPopover').then((m) => ({ default: m.BoostPopover }))
);
const FocusTimerPopover = lazy(() =>
  import('./components/FocusTimerPopover').then((m) => ({ default: m.FocusTimerPopover }))
);
const TabSearchPopover = lazy(() =>
  import('./components/TabSearchPopover').then((m) => ({ default: m.TabSearchPopover }))
);
const FindBar = lazy(() =>
  import('./components/FindBar').then((m) => ({ default: m.FindBar }))
);
const PermissionPromptBanner = lazy(() =>
  import('./components/PermissionPromptBanner').then((m) => ({
    default: m.PermissionPromptBanner,
  }))
);
const UpdateBanner = lazy(() =>
  import('./components/UpdateBanner').then((m) => ({ default: m.UpdateBanner }))
);
const ReaderOverlay = lazy(() =>
  import('./components/ReaderOverlay').then((m) => ({ default: m.ReaderOverlay }))
);
const SiteInfoPopover = lazy(() =>
  import('./components/popovers/SiteInfoPopover').then((m) => ({ default: m.SiteInfoPopover }))
);
const ShieldPopover = lazy(() =>
  import('./components/popovers/ShieldPopover').then((m) => ({ default: m.ShieldPopover }))
);
const EcoPopover = lazy(() =>
  import('./components/popovers/EcoPopover').then((m) => ({ default: m.EcoPopover }))
);
const TunnelPopover = lazy(() =>
  import('./components/popovers/TunnelPopover').then((m) => ({ default: m.TunnelPopover }))
);
const WorkspacePopover = lazy(() =>
  import('./components/popovers/WorkspacePopover').then((m) => ({ default: m.WorkspacePopover }))
);
const BrowserMenuPopover = lazy(() =>
  import('./components/popovers/BrowserMenuPopover').then((m) => ({
    default: m.BrowserMenuPopover,
  }))
);
const MediaHubPopover = lazy(() =>
  import('./components/popovers/MediaHubPopover').then((m) => ({ default: m.MediaHubPopover }))
);
const PasswordPopover = lazy(() =>
  import('./components/popovers/PasswordPopover').then((m) => ({ default: m.PasswordPopover }))
);
const DownloadsPopover = lazy(() =>
  import('./components/popovers/DownloadsPopover').then((m) => ({ default: m.DownloadsPopover }))
);
const ScreenshotPopover = lazy(() =>
  import('./components/popovers/ScreenshotPopover').then((m) => ({
    default: m.ScreenshotPopover,
  }))
);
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
const RegionCaptureOverlay = lazy(() =>
  import('./components/RegionCaptureOverlay').then((m) => ({ default: m.RegionCaptureOverlay }))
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

interface OverlayCutoutSyncProps {
  api: AetherAPI;
  showInternalPage: boolean;
  hasReaderContent: boolean;
  hasRegionCapture: boolean;
  hasStaticFloatingUi: boolean;
  showBookmarksBar: boolean;
  overlayRegionRef: React.RefObject<HTMLDivElement | null>;
  bookmarksRegionRef: React.RefObject<HTMLDivElement | null>;
  toolbarRegionRef: React.RefObject<HTMLDivElement | null>;
  radiusCacheRef: React.MutableRefObject<WeakMap<HTMLElement, number>>;
}

/** Isolated cutout observer so Omnibox dropdown flips never re-render BrowserShell. */
const OverlayCutoutSync: React.FC<OverlayCutoutSyncProps> = React.memo(
  ({
    api,
    showInternalPage,
    hasReaderContent,
    hasRegionCapture,
    hasStaticFloatingUi,
    showBookmarksBar,
    overlayRegionRef,
    bookmarksRegionRef,
    toolbarRegionRef,
    radiusCacheRef,
  }) => {
    const { omniboxDropdownOpen } = useOmniboxOverlay();
    const lastCutoutSigRef = useRef<string>('');
    const hasActiveFloatingUi = hasStaticFloatingUi || omniboxDropdownOpen;

    useEffect(() => {
      if (showInternalPage || hasReaderContent || hasRegionCapture) {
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
          showBookmarksBar ? bookmarksRegionRef.current : null,
          toolbarRegionRef.current,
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
        if (document.hidden || window.innerWidth === 0 || window.innerHeight === 0) return;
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
      if (showBookmarksBar && bookmarksRegionRef.current) {
        mo.observe(bookmarksRegionRef.current, { childList: true, subtree: true });
      }
      if (toolbarRegionRef.current) {
        mo.observe(toolbarRegionRef.current, { childList: true, subtree: true });
      }

      window.addEventListener('resize', scheduleSync);
      window.addEventListener('aether:sync-cutouts', scheduleSync);
      document.addEventListener('visibilitychange', scheduleSync);
      return () => {
        if (rafId) window.cancelAnimationFrame(rafId);
        mo.disconnect();
        ro?.disconnect();
        observedCutouts.clear();
        window.removeEventListener('resize', scheduleSync);
        window.removeEventListener('aether:sync-cutouts', scheduleSync);
        document.removeEventListener('visibilitychange', scheduleSync);
      };
    }, [
      api,
      showInternalPage,
      hasReaderContent,
      hasRegionCapture,
      hasActiveFloatingUi,
      omniboxDropdownOpen,
      showBookmarksBar,
      overlayRegionRef,
      bookmarksRegionRef,
      toolbarRegionRef,
      radiusCacheRef,
    ]);

    return null;
  }
);

const BrowserShell: React.FC = () => {
  const { api, settings } = useSettings();
  const { windowState } = useWindowState();
  const {
    workspaceTabs,
    activeTab,
    activeTabId,
    splitView,
    uncleanShutdown,
    dismissCrashBanner,
    toggleReaderMode,
    openInternalPage,
  } = useTabsCore();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { omniboxDropdownOpenRef } = useOmniboxOverlayDispatch();
  const {
    sidebarPanel,
    setSidebarPanel,
    verticalTabsCollapsed,
    activePopover,
    commandPaletteOpen,
    findBarOpen,
    clearDataModalOpen,
    zenMode,
    setZenMode,
    visualSwitcherOpen,
    setVisualSwitcherOpen,
    qrModalOpen,
    regionCaptureOpen,
    readerContent,
    tabContextMenu,
    focusOmnibox,
    setActivePopover,
    setCommandPaletteOpen,
    setFindBarOpen,
    setClearDataModalOpen,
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
    if (document.hidden || window.innerWidth === 0 || window.innerHeight === 0) return;
    const el = viewportRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const top = Math.round(rect.top);
    const left = Math.round(rect.left);
    const right = Math.max(0, Math.round(window.innerWidth - rect.right));
    const bottom = Math.max(0, Math.round(window.innerHeight - rect.bottom));
    api.window.setInsets({ top, left, right, bottom }).catch(() => {});
  }, [api]);

  useEffect(() => {
    const el = viewportRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => syncInsets());
    ro.observe(el);
    window.addEventListener('resize', syncInsets);
    document.addEventListener('visibilitychange', syncInsets);
    return () => {
      ro.disconnect();
      window.removeEventListener('resize', syncInsets);
      document.removeEventListener('visibilitychange', syncInsets);
    };
  }, [syncInsets]);

  useEffect(() => {
    syncInsets();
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

  const hasStaticOverlay =
    activePopover !== 'none' ||
    commandPaletteOpen ||
    findBarOpen ||
    clearDataModalOpen ||
    visualSwitcherOpen ||
    qrModalOpen ||
    regionCaptureOpen ||
    readerContent !== null ||
    tabContextMenu !== null;

  const findBarOpenRef = useRef(findBarOpen);
  findBarOpenRef.current = findBarOpen;
  const tRef = useRef(t);
  tRef.current = t;
  const zenDragCleanupRef = useRef<(() => void) | null>(null);
  const splitDragCleanupRef = useRef<(() => void) | null>(null);
  const [draggingSplitRatio, setDraggingSplitRatio] = useState<number | null>(null);

  useEffect(() => {
    return () => {
      zenDragCleanupRef.current?.();
      splitDragCleanupRef.current?.();
    };
  }, []);

  // Execute named shortcut actions (from either DOM keydown or native Rust IPC)
  const runShortcut = useCallback(
    async (shortcutId: string) => {
      try {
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
            if (hasStaticOverlay || omniboxDropdownOpenRef.current) {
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
            setSidebarPanel(sidebarPanel !== 'none' ? 'none' : 'bookmarks');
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
          case 'window.new':
            await api.window.newWindow();
            break;
          case 'window.fullscreen':
            await api.window.toggleFullScreen();
            break;
          case 'app.settings':
          case 'view.settings':
            await openInternalPage('settings');
            break;
          case 'tools.findInPage':
            if (findBarOpenRef.current) {
              window.dispatchEvent(new CustomEvent('aether:focus-findbar'));
            } else {
              setFindBarOpen(true);
            }
            break;
          case 'tools.findNext':
            if (findBarOpenRef.current) {
              window.dispatchEvent(new CustomEvent('aether:find-next'));
            } else {
              setFindBarOpen(true);
            }
            break;
          case 'tools.findPrev':
            if (findBarOpenRef.current) {
              window.dispatchEvent(new CustomEvent('aether:find-prev'));
            } else {
              setFindBarOpen(true);
            }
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
      } catch (err) {
        console.warn('[App] Shortcut failed:', shortcutId, err);
        showToast(t('common.actionFailed'), 'error');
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
      hasStaticOverlay,
      omniboxDropdownOpenRef,
      sidebarPanel,
      zenMode,
      visualSwitcherOpen,
      focusOmnibox,
      setActivePopover,
      setCommandPaletteOpen,
      setFindBarOpen,
      setClearDataModalOpen,
      setZenMode,
      setVisualSwitcherOpen,
      setSidebarPanel,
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

  const runShortcutRef = useRef(runShortcut);
  runShortcutRef.current = runShortcut;
  const escapeContextRef = useRef({
    hasStaticOverlay,
    hasPrompt: Boolean(currentPrompt),
    isLoading: Boolean(activeTab?.isLoading),
  });
  escapeContextRef.current = {
    hasStaticOverlay,
    hasPrompt: Boolean(currentPrompt),
    isLoading: Boolean(activeTab?.isLoading),
  };

  // Subscribe to shortcuts forwarded by native Rust WebView2 (bound once per api)
  useEffect(() => {
    return api.on.shortcutTriggered((shortcutId) => {
      void runShortcutRef.current(shortcutId);
    });
  }, [api]);

  const comboToActionMap = useMemo(() => {
    const resolved = resolveEffectiveShortcuts(settings.shortcutOverrides);
    const map = new Map<string, ShortcutActionId>();
    for (const [actionId, combo] of Object.entries(resolved) as Array<[ShortcutActionId, string]>) {
      if (combo) map.set(combo, actionId);
    }
    return map;
  }, [settings.shortcutOverrides]);
  const comboToActionMapRef = useRef(comboToActionMap);
  comboToActionMapRef.current = comboToActionMap;

  // Global keyboard listener inside renderer chrome (bound once, supports custom shortcut overrides)
  useEffect(() => {
    const dispatch = (id: string) => {
      void runShortcutRef.current(id);
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.defaultPrevented) return;
      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      if (e.key === 'Escape') {
        const esc = escapeContextRef.current;
        if (esc.hasStaticOverlay || omniboxDropdownOpenRef.current || esc.hasPrompt || esc.isLoading) {
          e.preventDefault();
          dispatch('nav.escape');
        }
        return;
      }

      const combo = eventToKeyCombo(e);
      if (combo) {
        const customAction = comboToActionMapRef.current.get(combo);
        if (customAction) {
          e.preventDefault();
          dispatch(customAction);
          return;
        }
      }

      // Secondary fixed/alias shortcuts that do not conflict with custom overrides
      if (e.key === 'F3') {
        e.preventDefault();
        dispatch(e.shiftKey ? 'tools.findPrev' : 'tools.findNext');
        return;
      }
      if (e.key === 'F5') {
        e.preventDefault();
        dispatch(ctrl ? 'nav.hardReload' : 'nav.reload');
        return;
      }
      if (e.key === 'F6') {
        e.preventDefault();
        dispatch('nav.focusOmnibox');
        return;
      }
      if (e.altKey && !ctrl && key === 'd') {
        e.preventDefault();
        dispatch('nav.focusOmnibox');
        return;
      }
      if (!ctrl) return;

      if (e.key === 'F4') {
        e.preventDefault();
        dispatch('tab.close');
      } else if (key === 'p' && e.shiftKey) {
        e.preventDefault();
        dispatch('view.commandPalette');
      } else if (key === 'i' && e.shiftKey) {
        e.preventDefault();
        dispatch('tools.devTools');
      } else if (e.key === 'PageUp') {
        e.preventDefault();
        dispatch('tab.prev');
      } else if (e.key === 'PageDown') {
        e.preventDefault();
        dispatch('tab.next');
      } else if (e.key === '+') {
        e.preventDefault();
        dispatch('view.zoomIn');
      } else if (/^[1-9]$/.test(e.key)) {
        e.preventDefault();
        dispatch(`tab.select-${e.key}`);
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [omniboxDropdownOpenRef]);

  // Global mouse side back/forward buttons inside chrome UI
  useEffect(() => {
    const onMouseUpSide = (e: MouseEvent) => {
      if (e.button === 3) {
        e.preventDefault();
        void runShortcutRef.current('nav.back');
      } else if (e.button === 4) {
        e.preventDefault();
        void runShortcutRef.current('nav.forward');
      }
    };
    window.addEventListener('mouseup', onMouseUpSide);
    return () => window.removeEventListener('mouseup', onMouseUpSide);
  }, []);

  // Optional Mouse Gestures (right-click drag when enabled in Settings)
  useEffect(() => {
    if (!settings.mouseGesturesEnabled) {
      setGestureHud(null);
      return;
    }

    const THRESHOLD = 48;
    const labelForSeq = (seq: string): string | null => {
      if (seq === 'L') return tRef.current('gestures.back');
      if (seq === 'R') return tRef.current('gestures.forward');
      if (seq === 'U') return tRef.current('gestures.newTab');
      if (seq === 'DR') return tRef.current('gestures.closeTab');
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

      if (seq === 'L') void runShortcutRef.current('nav.back');
      else if (seq === 'R') void runShortcutRef.current('nav.forward');
      else if (seq === 'U') void runShortcutRef.current('tab.new');
      else if (seq === 'DR') void runShortcutRef.current('tab.close');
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
  }, [settings.mouseGesturesEnabled]);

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
  const isPerfOpen =
    Boolean(activeTab?.url?.toLowerCase().startsWith('aether://performance')) ||
    activePopover === 'eco' ||
    sidebarPanel === 'performance';

  useEffect(() => {
    api.perf.setTelemetryActive(isPerfOpen).catch(() => {});
  }, [api, isPerfOpen]);

  const isFullScreen = windowState.isFullScreen;
  const hideChrome = isFullScreen;
  const edgeToEdge = isFullScreen || zenMode;

  // Reset cached border-radius values when theme or density mode changes
  useEffect(() => {
    radiusCacheRef.current = new WeakMap<HTMLElement, number>();
  }, [settings.theme, settings.compactMode]);

  // Live zero-freeze WebView2 cutout sync: scoped to overlay/toast/status/bookmarks regions
  // (never observing document.body) and caches borderRadius per element to avoid style recalcs.
  const showUpdateBanner =
    !bannerDismissed &&
    (updateState.status === 'available' ||
      updateState.status === 'downloading' ||
      updateState.status === 'ready');
  const hasStaticFloatingUi =
    activePopover !== 'none' ||
    commandPaletteOpen ||
    clearDataModalOpen ||
    visualSwitcherOpen ||
    qrModalOpen ||
    regionCaptureOpen ||
    tabContextMenu !== null ||
    currentPrompt !== null ||
    showUpdateBanner ||
    gestureHud !== null;

  return (
    <div
      className={`unified-frame flex flex-col w-full h-full text-chrome overflow-hidden ${
        settings.compactMode ? 'compact-mode' : ''
      }`}
    >
      <OverlayCutoutSync
        api={api}
        showInternalPage={showInternalPage}
        hasReaderContent={readerContent !== null}
        hasRegionCapture={regionCaptureOpen}
        hasStaticFloatingUi={hasStaticFloatingUi}
        showBookmarksBar={settings.showBookmarksBar}
        overlayRegionRef={overlayRegionRef}
        bookmarksRegionRef={bookmarksRegionRef}
        toolbarRegionRef={toolbarRegionRef}
        radiusCacheRef={radiusCacheRef}
      />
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
                zenDragCleanupRef.current?.();
                zenDragCleanupRef.current = null;
                api.window.toggleMaximize().catch(() => {
                  showToast(t('common.actionFailed'), 'error');
                });
                return;
              }
              const startX = e.clientX;
              const startY = e.clientY;
              zenDragCleanupRef.current?.();
              const cleanup = () => {
                window.removeEventListener('mousemove', onMove);
                window.removeEventListener('mouseup', cleanup);
                window.removeEventListener('blur', cleanup);
                if (zenDragCleanupRef.current === cleanup) {
                  zenDragCleanupRef.current = null;
                }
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
              zenDragCleanupRef.current = cleanup;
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
            <Suspense fallback={null}>{findBarOpen && <FindBar />}</Suspense>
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
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold hover:opacity-90"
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

            {splitView.enabled && !edgeToEdge && (
              <div
                role="separator"
                aria-orientation="vertical"
                aria-label={t('split.dragToResize')}
                title={t('split.dragToResize')}
                onDoubleClick={() => {
                  setDraggingSplitRatio(null);
                  void api.splitView.setRatio(0.5);
                }}
                onPointerDown={(e) => {
                  if (e.button !== 0) return;
                  const vp = viewportRef.current;
                  if (!vp) return;
                  e.preventDefault();
                  splitDragCleanupRef.current?.();
                  let raf = 0;
                  let pendingRatio = splitView.ratio;
                  const flushRatio = () => {
                    raf = 0;
                    void api.splitView.setRatio(pendingRatio);
                  };
                  const onMove = (ev: PointerEvent) => {
                    const rect = vp.getBoundingClientRect();
                    if (rect.width <= 0) return;
                    const raw = (ev.clientX - rect.left) / rect.width;
                    pendingRatio = Math.max(0.2, Math.min(0.8, Number(raw.toFixed(3))));
                    setDraggingSplitRatio(pendingRatio);
                    if (!raf) {
                      raf = window.requestAnimationFrame(flushRatio);
                    }
                  };
                  const cleanup = () => {
                    if (raf) {
                      window.cancelAnimationFrame(raf);
                      raf = 0;
                    }
                    window.removeEventListener('pointermove', onMove, true);
                    window.removeEventListener('pointerup', onUp, true);
                    window.removeEventListener('pointercancel', onUp, true);
                    window.removeEventListener('blur', onUp);
                    if (splitDragCleanupRef.current === cleanup) {
                      splitDragCleanupRef.current = null;
                    }
                    setDraggingSplitRatio(null);
                  };
                  const onUp = () => {
                    const finalR = pendingRatio;
                    cleanup();
                    void api.splitView.setRatio(finalR);
                  };
                  splitDragCleanupRef.current = cleanup;
                  window.addEventListener('pointermove', onMove, true);
                  window.addEventListener('pointerup', onUp, true);
                  window.addEventListener('pointercancel', onUp, true);
                  window.addEventListener('blur', onUp);
                }}
                className="group absolute top-0 bottom-0 z-20 w-[6px] cursor-col-resize flex items-center justify-center bg-chrome-bg/80 hover:bg-accent/25 transition-colors"
                style={{
                  left: `calc(${(draggingSplitRatio ?? splitView.ratio) * 100}% - 3px)`,
                }}
              >
                <span className="w-[2px] h-10 rounded-full bg-[var(--aether-border-strong)] group-hover:bg-accent transition-colors" />
              </div>
            )}

            {/* Dynamic-offset Reader View mounted cleanly inside viewport */}
            <Suspense fallback={null}>{readerContent && <ReaderOverlay />}</Suspense>
          </main>
        </div>

        {!edgeToEdge && <Sidebar />}
      </div>

      {/* Conditionally Mounted & Lazy-Loaded Overlays, Popovers & Modals (Zero wasted mounts!) */}
      <div ref={overlayRegionRef} className="contents">
        <div id="aether-floating-layer" className="contents" />
        <Suspense fallback={null}>
          {activePopover === 'site-info' && <SiteInfoPopover />}
          {activePopover === 'shield' && <ShieldPopover />}
          {activePopover === 'eco' && <EcoPopover />}
          {activePopover === 'tunnel' && <TunnelPopover />}
          {activePopover === 'workspace' && <WorkspacePopover />}
          {activePopover === 'menu' && <BrowserMenuPopover />}
          {activePopover === 'tab-search' && <TabSearchPopover />}
          {activePopover === 'translate' && <TranslatePopover />}
          {activePopover === 'boost' && <BoostPopover />}
          {activePopover === 'focus-timer' && <FocusTimerPopover />}
          {activePopover === 'media' && <MediaHubPopover />}
          {activePopover === 'screenshot' && <ScreenshotPopover />}
          {activePopover === 'password' && <PasswordPopover />}
          {activePopover === 'downloads' && <DownloadsPopover />}
          {qrModalOpen && <QrCodeModal />}
          {regionCaptureOpen && <RegionCaptureOverlay viewportRef={viewportRef} />}
          {visualSwitcherOpen && <VisualTabSwitcher />}
          {clearDataModalOpen && <ClearDataModal />}
          {commandPaletteOpen && <CommandPalette />}
          {tabContextMenu && <TabContextMenu />}
          {currentPrompt && <PermissionPromptBanner />}
          {showUpdateBanner && <UpdateBanner />}
        </Suspense>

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
