import React, { useCallback, useEffect, useRef } from 'react';
import { Maximize2 } from 'lucide-react';
import { INTERNAL_NEW_TAB_URL, MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import { BrowserProvider, useBrowser } from './store/useBrowserStore';
import { aetherExtras } from './services/aetherClient';
import { I18nProvider, useI18n } from './i18n';
import { Titlebar } from './components/Titlebar';
import { Toolbar } from './components/Toolbar';
import { BookmarksBar } from './components/BookmarksBar';
import { SplitViewBar } from './components/SplitViewBar';
import { VerticalTabBar } from './components/VerticalTabBar';
import { Sidebar } from './components/Sidebar';
import { TabContextMenu } from './components/TabContextMenu';
import { PageContextMenu } from './components/PageContextMenu';
import { TranslatePopover } from './components/TranslatePopover';
import { BoostPopover } from './components/BoostPopover';
import { FocusTimerPopover } from './components/FocusTimerPopover';
import { QrCodeModal } from './components/QrCodeModal';
import { VisualTabSwitcher } from './components/VisualTabSwitcher';
import { TabSearchPopover } from './components/TabSearchPopover';
import { ClearDataModal } from './components/ClearDataModal';
import { FindBar } from './components/FindBar';
import { CommandPalette } from './components/CommandPalette';
import { ReaderOverlay } from './components/ReaderOverlay';
import { ToastContainer } from './components/ToastContainer';
import { SiteInfoPopover } from './components/popovers/SiteInfoPopover';
import { ShieldPopover } from './components/popovers/ShieldPopover';
import { EcoPopover } from './components/popovers/EcoPopover';
import { WorkspacePopover } from './components/popovers/WorkspacePopover';
import { BrowserMenuPopover } from './components/popovers/BrowserMenuPopover';
import { InternalPageRouter } from './components/pages/InternalPageRouter';
import { isInternalUrl } from './utils/format';

const BrowserShell: React.FC = () => {
  const {
    api,
    workspaceTabs,
    activeTab,
    activeTabId,
    splitView,
    settings,
    windowState,
    sidebarPanel,
    verticalTabsCollapsed,
    bookmarks,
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
    statusBarText,
    overlayBackdropUrl,
    readerContent,
    tabContextMenu,
    pageContextMenu,
    focusOmnibox,
    setActivePopover,
    setCommandPaletteOpen,
    setFindBarOpen,
    setClearDataModalOpen,
    toggleSidebarPanel,
    toggleReaderMode,
    openInternalPage,
    refreshBookmarks,
    closeAllOverlays,
    showToast,
  } = useBrowser();
  const { t } = useI18n();

  const viewportRef = useRef<HTMLDivElement>(null);

  // Sync exact native WebContentsView / WebView2 insets whenever chrome geometry changes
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
    splitView.enabled,
    sidebarPanel,
    verticalTabsCollapsed,
    findBarOpen,
    zenMode,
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
    tabContextMenu !== null ||
    pageContextMenu !== null;

  // Execute named shortcut actions (from either DOM keydown or native Rust / Electron IPC)
  const runShortcut = useCallback(
    async (shortcutId: string) => {
      // Handle tab.select-1..9 and tab.index.1..9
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
          if (restored) showToast(`Reopened "${restored.title || restored.url}"`, 'info');
          break;
        }
        case 'tab.next': {
          if (workspaceTabs.length < 2 || !activeTabId) break;
          const idx = workspaceTabs.findIndex((t) => t.id === activeTabId);
          const next = workspaceTabs[(idx + 1) % workspaceTabs.length];
          if (next) await api.tabs.activate(next.id);
          break;
        }
        case 'tab.prev': {
          if (workspaceTabs.length < 2 || !activeTabId) break;
          const idx = workspaceTabs.findIndex((t) => t.id === activeTabId);
          const prev = workspaceTabs[(idx - 1 + workspaceTabs.length) % workspaceTabs.length];
          if (prev) await api.tabs.activate(prev.id);
          break;
        }
        case 'tab.hibernateAll': {
          const count = await api.tabs.hibernateInactive();
          showToast(
            count > 0 ? `Hibernated ${count} inactive tab(s)` : 'No inactive tabs to hibernate',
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
            closeAllOverlays();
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
            showToast('Exited Split View', 'info');
          } else {
            await api.splitView.enable();
            showToast('Split View enabled', 'info');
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
          await toggleReaderMode();
          break;
        case 'view.zoomIn':
          if (activeTab) {
            const z = Math.min(MAX_ZOOM_FACTOR, Number((activeTab.zoomFactor + 0.1).toFixed(2)));
            await api.tabs.setZoom(activeTab.id, z);
            showToast(`Zoom ${Math.round(z * 100)}%`, 'info');
          }
          break;
        case 'view.zoomOut':
          if (activeTab) {
            const z = Math.max(MIN_ZOOM_FACTOR, Number((activeTab.zoomFactor - 0.1).toFixed(2)));
            await api.tabs.setZoom(activeTab.id, z);
            showToast(`Zoom ${Math.round(z * 100)}%`, 'info');
          }
          break;
        case 'view.zoomReset':
          if (activeTabId) {
            await api.tabs.setZoom(activeTabId, 1);
            showToast('Zoom reset to 100%', 'info');
          }
          break;
        case 'window.fullscreen':
          await api.window.toggleFullScreen();
          break;
        case 'app.settings':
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
            showToast('Bookmark removed', 'info');
          } else {
            await api.bookmarks.add({
              title: activeTab.title || activeTab.url,
              url: activeTab.url,
              favicon: activeTab.favicon,
              folder: 'Bookmarks Bar',
            });
            showToast('Saved to Bookmarks Bar', 'success');
          }
          await refreshBookmarks();
          break;
        }
        case 'tools.print':
          if (activeTabId) await api.tabs.print(activeTabId);
          break;
        case 'tools.screenshot': {
          if (!activeTabId) break;
          const res = await api.tabs.captureScreenshot(activeTabId);
          showToast(res ? 'Screenshot saved' : 'Screenshot unavailable', res ? 'success' : 'info');
          break;
        }
        case 'privacy.privateTab':
          await api.tabs.create({ isPrivate: true, activate: true });
          focusOmnibox();
          break;
        case 'privacy.shieldPanel':
          await openInternalPage('settings');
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
            await aetherExtras.copyCleanUrl(activeTabId, activeTab.url);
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
      showToast,
      t,
    ]
  );

  // Subscribe to shortcuts forwarded by native Rust WebView2 / Electron main process
  useEffect(() => {
    return api.on.shortcutTriggered((shortcutId) => {
      runShortcut(shortcutId);
    });
  }, [api, runShortcut]);

  // Global keyboard listener inside renderer chrome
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
          closeAllOverlays();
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
        runShortcut('tab.visual-switcher');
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
  }, [hasAnyOverlay, activeTab?.isLoading, runShortcut, closeAllOverlays]);

  const showInternalPage = !activeTab || isInternalUrl(activeTab.url);

  const isFullScreen = windowState.isFullScreen;
  const hideChrome = isFullScreen;
  const edgeToEdge = isFullScreen || zenMode;

  return (
    <div className="unified-frame flex flex-col w-full h-full text-chrome overflow-hidden">
      {/* True Edge-to-Edge Fullscreen hides ALL chrome; Zen Mode shows 28px strip; Normal shows full chrome */}
      {!hideChrome &&
        (zenMode ? (
          <div className="app-drag flex items-center justify-between h-7 px-3 bg-chrome-bg border-b border-chrome text-[11px] shrink-0 select-none">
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
            <Toolbar />
            {settings.showBookmarksBar && <BookmarksBar />}
            <SplitViewBar />
            <FindBar />
          </>
        ))}

      {/* Main Content Area: Vertical Tab Bar + Architectural Inset Viewport + Right Sidebar */}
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
              <div className="relative w-full h-full bg-chrome-bg overflow-hidden">
                {overlayBackdropUrl && (
                  <>
                    <img
                      src={overlayBackdropUrl}
                      alt=""
                      className="w-full h-full object-cover pointer-events-none select-none"
                    />
                    <div className="absolute inset-0 bg-black/15 pointer-events-none" />
                  </>
                )}
              </div>
            )}
          </main>
        </div>

        {!edgeToEdge && <Sidebar />}
      </div>

      {/* Overlays, Popovers & Context Menus */}
      <SiteInfoPopover />
      <ShieldPopover />
      <EcoPopover />
      <WorkspacePopover />
      <BrowserMenuPopover />
      <TabSearchPopover />
      <TranslatePopover />
      <BoostPopover />
      <FocusTimerPopover />
      <QrCodeModal />
      <VisualTabSwitcher />
      <TabContextMenu />
      <PageContextMenu />
      <ClearDataModal />
      <CommandPalette />
      <ReaderOverlay />

      {/* Bottom-Left Link Hover Status Pill (zero GPU blur) */}
      {statusBarText && (
        <div className="fixed bottom-1.5 left-1.5 z-40 max-w-[60vw] px-2.5 py-0.5 rounded-md bg-chrome-surface border border-chrome text-[11px] text-chrome-muted truncate pointer-events-none shadow-sm">
          {statusBarText}
        </div>
      )}

      {/* Lightweight Bottom-Right Toast Stack */}
      <ToastContainer />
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
