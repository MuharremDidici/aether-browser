import {
  BOOKMARKS_BAR_FOLDER_ID,
  INTERNAL_NEW_TAB_URL,
  MAX_ZOOM_FACTOR,
  MIN_ZOOM_FACTOR,
} from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type {
  ChromeStyleMode,
  SplitLayoutPreset,
  Tab,
  TabLayoutMode,
  Workspace,
} from '@shared/types';
import type {
  ActivePopover,
  ExtendedSidebarPanel,
  ToastTone,
} from '../store/types';
import type { PermissionDecision, PermissionPromptPayload } from '@shared/security-types';
import { isInternalUrl } from '../utils/format';

export interface ShortcutShellState {
  activeTabId: string | null;
  workspaces: Workspace[];
  activeWorkspaceId: string;
  splitViewShowing: boolean;
  tabLayout: TabLayoutMode;
  chromeStyle: ChromeStyleMode;
  showBookmarksBar: boolean;
  homepageUrl: string;
  isFullScreen: boolean;
  fullscreenChromeRevealed: boolean;
  hasStaticOverlay: boolean;
  glassDrawerOpen: boolean;
  sidebarPanel: ExtendedSidebarPanel;
  sidebarAppOpen: boolean;
  zenMode: boolean;
  visualSwitcherOpen: boolean;
  currentPrompt: PermissionPromptPayload | null;
  sidebarAutoHide: boolean;
  glanceOpen: boolean;
  glanceEnabled: boolean;
  splitLayout: SplitLayoutPreset;
  splitMaxPanes: number;
  globalLauncherEnabled: boolean;
  defaultZoomFactor: number;
}

export interface ShortcutRunnerDeps {
  api: AetherAPI;
  state: ShortcutShellState;
  allTabs: Tab[];
  tr: (key: string) => string;
  source: 'chrome' | 'web';
  omniboxDropdownOpen: boolean;
  lastSidebarPanel: Exclude<ExtendedSidebarPanel, 'none'>;
  onDismissFullscreenChrome?: () => void;
  refreshBookmarks: () => Promise<void>;
  focusOmnibox: () => void;
  setActivePopover: (popover: ActivePopover) => void;
  setCommandPaletteOpen: (open: boolean) => void;
  setFindBarOpen: (open: boolean) => void;
  findBarOpen: boolean;
  setClearDataModalOpen: (open: boolean) => void;
  setZenMode: (zen: boolean) => void;
  setVisualSwitcherOpen: (open: boolean) => void;
  setGlassDrawerOpen?: (open: boolean) => void;
  setSidebarPanel: (panel: ExtendedSidebarPanel) => void;
  closeSidebarApp: () => Promise<unknown>;
  toggleReaderMode: () => Promise<void>;
  openInternalPage: (page: string) => Promise<void>;
  closeAllOverlays: (activeTabId?: string | null) => void;
  respondPermissionPrompt: (decision: PermissionDecision, remember: boolean) => Promise<void>;
  openGlance?: (url: string, sourceTabId?: string | null) => Promise<void>;
  closeGlance?: () => Promise<void>;
  showToast: (msg: string, tone?: ToastTone) => void;
}

/**
 * Executes a resolved shortcut action ID against the live shell state and IPC API.
 */
export async function executeShortcutAction(
  shortcutId: string,
  deps: ShortcutRunnerDeps
): Promise<void> {
  const {
    api,
    state: s,
    allTabs,
    tr,
    source,
    omniboxDropdownOpen,
    lastSidebarPanel,
    onDismissFullscreenChrome,
    refreshBookmarks,
    focusOmnibox,
    setActivePopover,
    setCommandPaletteOpen,
    setFindBarOpen,
    findBarOpen,
    setClearDataModalOpen,
    setZenMode,
    setVisualSwitcherOpen,
    setGlassDrawerOpen,
    setSidebarPanel,
    closeSidebarApp,
    toggleReaderMode,
    openInternalPage,
    closeAllOverlays,
    respondPermissionPrompt,
    openGlance,
    closeGlance,
    showToast,
  } = deps;

  const currentWorkspaceTabs = allTabs.filter((tab) => tab.workspaceId === s.activeWorkspaceId);
  const currentActiveTab =
    allTabs.find((tab) => tab.id === s.activeTabId && tab.workspaceId === s.activeWorkspaceId) ??
    null;

  if (shortcutId.startsWith('workspace.select-')) {
    const idx = Number(shortcutId.slice('workspace.select-'.length)) - 1;
    const targetWs = s.workspaces[idx];
    if (targetWs && targetWs.id !== s.activeWorkspaceId) {
      await api.workspaces.switch(targetWs.id);
    }
    return;
  }
  if (shortcutId.startsWith('tab.select-') || shortcutId.startsWith('tab.index.')) {
    const prefix = shortcutId.startsWith('tab.select-') ? 'tab.select-' : 'tab.index.';
    const n = Number(shortcutId.slice(prefix.length));
    if (n >= 1 && n <= 9) {
      const target =
        n === 9
          ? currentWorkspaceTabs[currentWorkspaceTabs.length - 1]
          : currentWorkspaceTabs[n - 1];
      if (target) await api.tabs.activate(target.id);
    }
    return;
  }

  // Allow core navigation/search/find shortcuts (Ctrl+F, F3, Ctrl+K, Ctrl+L, Ctrl+Shift+A)
  // in F11 Fullscreen while keeping toolbar-anchored popovers and docked sidebar blocked.
  if (
    s.isFullScreen &&
    (shortcutId === 'privacy.clear-data' ||
      shortcutId === 'tab.visual-switcher' ||
      shortcutId === 'privacy.shieldPanel' ||
      shortcutId === 'security.shieldPopover' ||
      shortcutId === 'tools.screenshot' ||
      shortcutId === 'view.sidebar')
  ) {
    return;
  }

  switch (shortcutId) {
    case 'tab.new':
      await api.tabs.create({ activate: true });
      if (s.isFullScreen) {
        window.dispatchEvent(
          new CustomEvent('aether:fullscreen-reveal-chrome', {
            detail: { focusSearch: false },
          })
        );
      }
      focusOmnibox();
      break;
    case 'tab.close':
      if (currentActiveTab && !currentActiveTab.isPinned) {
        await api.tabs.close(currentActiveTab.id);
      }
      break;
    case 'tab.reopen': {
      const restored = await api.tabs.reopenClosed();
      if (restored) {
        showToast(`${tr('tabs.reopenClosed')}: ${restored.title || restored.url}`, 'info');
      }
      break;
    }
    case 'tab.next': {
      if (currentWorkspaceTabs.length < 2 || !s.activeTabId) break;
      const idx = currentWorkspaceTabs.findIndex((tab) => tab.id === s.activeTabId);
      const next = currentWorkspaceTabs[(idx + 1) % currentWorkspaceTabs.length];
      if (next) await api.tabs.activate(next.id);
      break;
    }
    case 'tab.prev': {
      if (currentWorkspaceTabs.length < 2 || !s.activeTabId) break;
      const idx = currentWorkspaceTabs.findIndex((tab) => tab.id === s.activeTabId);
      const prev =
        currentWorkspaceTabs[(idx - 1 + currentWorkspaceTabs.length) % currentWorkspaceTabs.length];
      if (prev) await api.tabs.activate(prev.id);
      break;
    }
    case 'tab.mute':
      if (s.activeTabId) await api.tabs.toggleMute(s.activeTabId);
      break;
    case 'tab.hibernateAll': {
      const count = await api.tabs.hibernateInactive();
      showToast(
        count > 0 ? `${count} ${tr('tabs.hibernated')}` : tr('eco.hibernateNow'),
        'success'
      );
      break;
    }
    case 'nav.focusOmnibox':
      if (s.isFullScreen) {
        window.dispatchEvent(
          new CustomEvent('aether:fullscreen-reveal-chrome', {
            detail: { focusSearch: false },
          })
        );
      }
      focusOmnibox();
      break;
    case 'nav.focusSearch':
      if (s.isFullScreen) {
        window.dispatchEvent(
          new CustomEvent('aether:fullscreen-reveal-chrome', {
            detail: { focusSearch: true },
          })
        );
      } else {
        window.dispatchEvent(new CustomEvent('aether:focus-omnibox-search'));
      }
      break;
    case 'nav.reload':
      if (s.activeTabId) await api.tabs.reload(s.activeTabId, false);
      break;
    case 'nav.hardReload':
      if (s.activeTabId) await api.tabs.reload(s.activeTabId, true);
      break;
    case 'nav.back':
      if (s.activeTabId) await api.tabs.goBack(s.activeTabId);
      break;
    case 'nav.forward':
      if (s.activeTabId) await api.tabs.goForward(s.activeTabId);
      break;
    case 'nav.home':
      if (s.activeTabId) {
        await api.tabs.navigate(s.activeTabId, s.homepageUrl || INTERNAL_NEW_TAB_URL);
      }
      break;
    case 'nav.stop':
      if (s.activeTabId) await api.tabs.stop(s.activeTabId);
      break;
    case 'nav.escape':
      if (s.hasStaticOverlay || omniboxDropdownOpen) {
        closeAllOverlays(s.activeTabId);
        if (s.glassDrawerOpen) setGlassDrawerOpen?.(false);
      } else if (s.isFullScreen && s.fullscreenChromeRevealed) {
        onDismissFullscreenChrome?.();
      } else if (source !== 'web' && s.currentPrompt) {
        await respondPermissionPrompt('deny', false);
      } else if (source !== 'web' && s.sidebarPanel !== 'none') {
        setSidebarPanel('none');
      } else if (source !== 'web' && s.sidebarAppOpen) {
        await closeSidebarApp();
      } else if (currentActiveTab?.isLoading && s.activeTabId) {
        await api.tabs.stop(s.activeTabId);
      }
      break;
    case 'view.commandPalette':
      setCommandPaletteOpen(true);
      break;
    case 'view.splitView':
      if (s.splitViewShowing) {
        await api.splitView.disable();
        showToast(tr('split.exit'), 'info');
      } else {
        await api.splitView.enable(s.activeTabId ?? undefined);
        showToast(tr('toolbar.splitView'), 'info');
      }
      break;
    case 'view.sidebar':
      setSidebarPanel(s.sidebarPanel !== 'none' ? 'none' : lastSidebarPanel);
      break;
    case 'view.bookmarksBar':
      await api.settings.update({ showBookmarksBar: !s.showBookmarksBar });
      break;
    case 'view.verticalTabs': {
      const nextVertical = s.tabLayout !== 'vertical';
      await api.settings.update({
        tabLayout: nextVertical ? 'vertical' : 'horizontal',
        chromeStyle: nextVertical
          ? 'spatial'
          : s.chromeStyle === 'classic'
            ? 'classic'
            : 'island',
      });
      break;
    }
    case 'view.readerMode':
      await toggleReaderMode();
      break;
    case 'view.zoomIn':
      if (currentActiveTab) {
        const z = Math.min(MAX_ZOOM_FACTOR, Number((currentActiveTab.zoomFactor + 0.1).toFixed(2)));
        await api.tabs.setZoom(currentActiveTab.id, z);
        showToast(`${tr('menu.zoom')} ${Math.round(z * 100)}%`, 'info');
      }
      break;
    case 'view.zoomOut':
      if (currentActiveTab) {
        const z = Math.max(MIN_ZOOM_FACTOR, Number((currentActiveTab.zoomFactor - 0.1).toFixed(2)));
        await api.tabs.setZoom(currentActiveTab.id, z);
        showToast(`${tr('menu.zoom')} ${Math.round(z * 100)}%`, 'info');
      }
      break;
    case 'view.zoomReset':
      if (s.activeTabId) {
        const rawDefault = s.defaultZoomFactor;
        const target =
          typeof rawDefault === 'number' && Number.isFinite(rawDefault)
            ? Math.max(MIN_ZOOM_FACTOR, Math.min(MAX_ZOOM_FACTOR, Number(rawDefault.toFixed(2))))
            : 1;
        await api.tabs.setZoom(s.activeTabId, target);
        showToast(`${tr('menu.zoom')} ${Math.round(target * 100)}%`, 'info');
      }
      break;
    case 'window.new':
      await api.window.newWindow();
      break;
    case 'window.fullscreen':
      await api.window.toggleFullScreen();
      break;
    case 'app.settings':
      await openInternalPage('settings');
      break;
    case 'tools.findInPage':
      if (findBarOpen) {
        window.dispatchEvent(new CustomEvent('aether:focus-findbar'));
      } else {
        setFindBarOpen(true);
      }
      break;
    case 'tools.findNext':
      if (findBarOpen) {
        window.dispatchEvent(new CustomEvent('aether:find-next'));
      } else {
        setFindBarOpen(true);
      }
      break;
    case 'tools.findPrev':
      if (findBarOpen) {
        window.dispatchEvent(new CustomEvent('aether:find-prev'));
      } else {
        setFindBarOpen(true);
      }
      break;
    case 'tools.devTools':
      if (s.activeTabId) await api.tabs.toggleDevTools(s.activeTabId);
      break;
    case 'tools.downloads':
      await openInternalPage('downloads');
      break;
    case 'tools.history':
      await openInternalPage('history');
      break;
    case 'tools.bookmarks':
      await openInternalPage('bookmarks');
      break;
    case 'tools.viewSource':
      if (currentActiveTab && /^https?:\/\//i.test(currentActiveTab.url)) {
        await api.tabs.viewSource(currentActiveTab.id);
      }
      break;
    case 'tools.bookmark': {
      if (!currentActiveTab || isInternalUrl(currentActiveTab.url)) break;
      const ev = new CustomEvent('aether:open-bookmark-popover', { cancelable: true });
      window.dispatchEvent(ev);
      if (!ev.defaultPrevented) {
        const alreadyBookmarked = await api.bookmarks.isBookmarked(currentActiveTab.url);
        if (!alreadyBookmarked) {
          await api.bookmarks.add({
            title: currentActiveTab.title || currentActiveTab.url,
            url: currentActiveTab.url,
            favicon: currentActiveTab.favicon,
            folder: BOOKMARKS_BAR_FOLDER_ID,
          });
          await refreshBookmarks();
          showToast(tr('toolbar.bookmarkPage'), 'success');
        }
      }
      break;
    }
    case 'tools.print':
      if (s.activeTabId) await api.tabs.print(s.activeTabId);
      break;
    case 'tools.screenshot':
      setActivePopover('screenshot');
      break;
    case 'privacy.privateTab':
      await api.window.newWindow({ isPrivate: true });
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
      setZenMode(!s.zenMode);
      break;
    case 'tab.visual-switcher':
      setVisualSwitcherOpen(!s.visualSwitcherOpen);
      break;
    case 'nav.copy-clean-url':
      if (currentActiveTab && s.activeTabId) {
        const copied = await api.tabs.copyCleanUrl(s.activeTabId, currentActiveTab.url);
        if (copied) {
          showToast(tr('qr.copiedClean'), 'success');
        } else {
          showToast(tr('common.actionFailed'), 'error');
        }
      }
      break;
    case 'workspace.next': {
      if (s.workspaces.length < 2) break;
      const idx = s.workspaces.findIndex((w) => w.id === s.activeWorkspaceId);
      const next = s.workspaces[(idx + 1 + s.workspaces.length) % s.workspaces.length];
      if (next && next.id !== s.activeWorkspaceId) {
        await api.workspaces.switch(next.id);
      }
      break;
    }
    case 'workspace.prev': {
      if (s.workspaces.length < 2) break;
      const idx = s.workspaces.findIndex((w) => w.id === s.activeWorkspaceId);
      const prev = s.workspaces[(idx - 1 + s.workspaces.length) % s.workspaces.length];
      if (prev && prev.id !== s.activeWorkspaceId) {
        await api.workspaces.switch(prev.id);
      }
      break;
    }
    case 'workspace.lock':
      if (s.activeWorkspaceId) {
        await api.workspaces.lock?.(s.activeWorkspaceId);
      }
      break;
    case 'view.compactSidebar':
      await api.settings.update({ sidebarAutoHide: !s.sidebarAutoHide });
      break;
    case 'view.glance':
      if (!s.glanceEnabled) break;
      if (s.glanceOpen) {
        await closeGlance?.();
      } else if (currentActiveTab && !isInternalUrl(currentActiveTab.url)) {
        await openGlance?.(currentActiveTab.url, currentActiveTab.id);
      }
      break;
    case 'view.splitCycleLayout': {
      const presets: SplitLayoutPreset[] =
        s.splitMaxPanes >= 4
          ? ['cols-2', 'rows-2', 'cols-3', 'rows-3', 'main-left-3', 'main-top-3', 'grid-4']
          : ['cols-2', 'rows-2'];
      const next = presets[(presets.indexOf(s.splitLayout) + 1) % presets.length] ?? 'cols-2';
      await api.splitView.setLayout?.(next);
      break;
    }
    case 'tab.pinEssential':
      if (currentActiveTab) {
        await api.tabs.setPinTier?.(
          currentActiveTab.id,
          currentActiveTab.pinTier === 'essential' ? 'none' : 'essential',
          currentActiveTab.workspaceId
        );
      }
      break;
    case 'tools.globalLauncher':
      if (s.globalLauncherEnabled && !s.isFullScreen) {
        setCommandPaletteOpen(true);
      }
      break;
  }
}
