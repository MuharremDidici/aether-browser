import React, { useCallback, useEffect, useMemo, useRef } from 'react';
import {
  BOOKMARKS_BAR_FOLDER_ID,
  INTERNAL_NEW_TAB_URL,
  MAX_ZOOM_FACTOR,
  MIN_ZOOM_FACTOR,
} from '@shared/constants';
import {
  eventToKeyCombo,
  resolveEffectiveShortcuts,
  type ShortcutActionId,
} from '@shared/shortcuts';
import type { SplitLayoutPreset } from '@shared/types';
import {
  useApi,
  useBookmarksActions,
  useBoosts,
  useCapabilities,
  useOmniboxOverlayDispatch,
  useOverlayCore,
  usePermissionPrompt,
  useSettingsCore,
  useSidebarApp,
  useTabsCore,
  useTabsRef,
  useToast,
  useWindowState,
} from '../store/useBrowserStore';
import { hasActiveFocusTrap } from '../hooks/useFocusTrap';
import { useI18n } from '../i18n';
import { isInternalUrl } from '../utils/format';
import { isSplitViewShowingForTab } from '../utils/splitView';

export interface ShellShortcutControllerProps {
  fullscreenChromeRevealed?: boolean;
  onDismissFullscreenChrome?: () => void;
}

/** Isolated shortcut & keydown dispatcher using TabsRefContext and BookmarksActionsContext. */
export const ShellShortcutController: React.FC<ShellShortcutControllerProps> = React.memo(
  ({ fullscreenChromeRevealed = false, onDismissFullscreenChrome }) => {
    const api = useApi();
    const capabilities = useCapabilities();
    const { settings } = useSettingsCore();
    const { windowState } = useWindowState();
    const {
      activeTabId,
      workspaces,
      activeWorkspaceId,
      splitView,
      toggleReaderMode,
      openInternalPage,
    } = useTabsCore();
    const tabsRef = useTabsRef();
    const { refreshBookmarks } = useBookmarksActions();
    const refreshBookmarksRef = useRef(refreshBookmarks);
    refreshBookmarksRef.current = refreshBookmarks;
    const { omniboxDropdownOpenRef } = useOmniboxOverlayDispatch();
    const {
      sidebarPanel,
      setSidebarPanel,
      glassDrawerOpen = false,
      setGlassDrawerOpen,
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
      glance,
      openGlance,
      closeGlance,
    } = useOverlayCore();
    const { showToast } = useToast();
    const { currentPrompt, respondPermissionPrompt } = usePermissionPrompt();
    const { sidebarAppState, closeSidebarApp } = useSidebarApp();
    const { t } = useI18n();

    const findBarOpenRef = useRef(findBarOpen);
    findBarOpenRef.current = findBarOpen;
    const lastSidebarPanelRef = useRef<Exclude<typeof sidebarPanel, 'none'>>('ai');
    useEffect(() => {
      if (sidebarPanel !== 'none') {
        lastSidebarPanelRef.current = sidebarPanel;
      }
    }, [sidebarPanel]);
    if (sidebarPanel !== 'none') {
      lastSidebarPanelRef.current = sidebarPanel;
    }
    const tRef = useRef(t);
    tRef.current = t;
    const onDismissFullscreenChromeRef = useRef(onDismissFullscreenChrome);
    onDismissFullscreenChromeRef.current = onDismissFullscreenChrome;

    const hasStaticOverlay =
      activePopover !== 'none' ||
      commandPaletteOpen ||
      findBarOpen ||
      clearDataModalOpen ||
      visualSwitcherOpen ||
      qrModalOpen ||
      regionCaptureOpen ||
      glassDrawerOpen ||
      readerContent !== null ||
      tabContextMenu !== null;

    const rawChromeStyle = settings.chromeStyle ?? 'island';
    const effectiveChromeStyle =
      settings.tabLayout === 'horizontal' && rawChromeStyle === 'spatial'
        ? 'island'
        : rawChromeStyle;

    const splitViewShowing = isSplitViewShowingForTab(splitView, activeTabId);

    const shellStateRef = useRef({
      activeTabId,
      workspaces,
      activeWorkspaceId,
      splitViewShowing,
      tabLayout: settings.tabLayout,
      chromeStyle: effectiveChromeStyle,
      showBookmarksBar: settings.showBookmarksBar,
      homepageUrl: settings.homepageUrl,
      isFullScreen: windowState.isFullScreen,
      fullscreenChromeRevealed,
      hasStaticOverlay,
      glassDrawerOpen,
      sidebarPanel,
      sidebarAppOpen: Boolean(sidebarAppState.open),
      zenMode,
      visualSwitcherOpen,
      currentPrompt,
      sidebarAutoHide: Boolean(settings.sidebarAutoHide),
      glanceOpen: Boolean(glance?.open),
      glanceEnabled: capabilities.glanceEnabled,
      splitLayout: splitView.layout ?? ('cols-2' as SplitLayoutPreset),
      splitMaxPanes: capabilities.splitMaxPanes ?? 2,
      globalLauncherEnabled: settings.globalLauncherEnabled ?? true,
    });
    shellStateRef.current = {
      activeTabId,
      workspaces,
      activeWorkspaceId,
      splitViewShowing,
      tabLayout: settings.tabLayout,
      chromeStyle: effectiveChromeStyle,
      showBookmarksBar: settings.showBookmarksBar,
      homepageUrl: settings.homepageUrl,
      isFullScreen: windowState.isFullScreen,
      fullscreenChromeRevealed,
      hasStaticOverlay,
      glassDrawerOpen,
      sidebarPanel,
      sidebarAppOpen: Boolean(sidebarAppState.open),
      zenMode,
      visualSwitcherOpen,
      currentPrompt,
      sidebarAutoHide: Boolean(settings.sidebarAutoHide),
      glanceOpen: Boolean(glance?.open),
      glanceEnabled: capabilities.glanceEnabled,
      splitLayout: splitView.layout ?? ('cols-2' as SplitLayoutPreset),
      splitMaxPanes: capabilities.splitMaxPanes ?? 2,
      globalLauncherEnabled: settings.globalLauncherEnabled ?? true,
    };

    const runShortcut = useCallback(
      async (shortcutId: string, source: 'chrome' | 'web' = 'chrome') => {
        const s = shellStateRef.current;
        const tr = tRef.current;
        const allTabs = tabsRef.current ?? [];
        const currentWorkspaceTabs = allTabs.filter(
          (tab) => tab.workspaceId === s.activeWorkspaceId
        );
        const currentActiveTab =
          allTabs.find(
            (tab) => tab.id === s.activeTabId && tab.workspaceId === s.activeWorkspaceId
          ) ?? null;

        try {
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
                currentWorkspaceTabs[
                  (idx - 1 + currentWorkspaceTabs.length) % currentWorkspaceTabs.length
                ];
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
            case 'nav.focus-omnibox':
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
              if (s.hasStaticOverlay || omniboxDropdownOpenRef.current) {
                closeAllOverlays(s.activeTabId);
                if (s.glassDrawerOpen) setGlassDrawerOpen?.(false);
              } else if (s.isFullScreen && s.fullscreenChromeRevealed) {
                onDismissFullscreenChromeRef.current?.();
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
              setSidebarPanel(s.sidebarPanel !== 'none' ? 'none' : lastSidebarPanelRef.current);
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
            case 'tools.readerMode':
              await toggleReaderMode();
              break;
            case 'view.zoomIn':
              if (currentActiveTab) {
                const z = Math.min(
                  MAX_ZOOM_FACTOR,
                  Number((currentActiveTab.zoomFactor + 0.1).toFixed(2))
                );
                await api.tabs.setZoom(currentActiveTab.id, z);
                showToast(`${tr('menu.zoom')} ${Math.round(z * 100)}%`, 'info');
              }
              break;
            case 'view.zoomOut':
              if (currentActiveTab) {
                const z = Math.max(
                  MIN_ZOOM_FACTOR,
                  Number((currentActiveTab.zoomFactor - 0.1).toFixed(2))
                );
                await api.tabs.setZoom(currentActiveTab.id, z);
                showToast(`${tr('menu.zoom')} ${Math.round(z * 100)}%`, 'info');
              }
              break;
            case 'view.zoomReset':
              if (s.activeTabId) {
                await api.tabs.setZoom(s.activeTabId, 1);
                showToast(`${tr('menu.zoom')} 100%`, 'info');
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
                  await refreshBookmarksRef.current();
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
              const next =
                presets[(presets.indexOf(s.splitLayout) + 1) % presets.length] ?? 'cols-2';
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
        } catch (err) {
          console.warn('[App] Shortcut failed:', shortcutId, err);
          showToast(tr('common.actionFailed'), 'error');
        }
      },
      [
        api,
        tabsRef,
        omniboxDropdownOpenRef,
        focusOmnibox,
        setActivePopover,
        setCommandPaletteOpen,
        setFindBarOpen,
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
      ]
    );

    const runShortcutRef = useRef(runShortcut);
    runShortcutRef.current = runShortcut;
    const activeTabForEsc = useMemo(
      () =>
        (tabsRef.current ?? []).find(
          (tab) => tab.id === activeTabId && tab.workspaceId === activeWorkspaceId
        ) ?? null,
      [tabsRef, activeTabId, activeWorkspaceId]
    );
    const escapeContextRef = useRef({
      hasStaticOverlay,
      hasFullscreenChrome: windowState.isFullScreen && fullscreenChromeRevealed,
      hasPrompt: Boolean(currentPrompt),
      hasSidebar: sidebarPanel !== 'none' || Boolean(sidebarAppState.open),
      isLoading: Boolean(activeTabForEsc?.isLoading),
    });
    escapeContextRef.current = {
      hasStaticOverlay,
      hasFullscreenChrome: windowState.isFullScreen && fullscreenChromeRevealed,
      hasPrompt: Boolean(currentPrompt),
      hasSidebar: sidebarPanel !== 'none' || Boolean(sidebarAppState.open),
      isLoading: Boolean(activeTabForEsc?.isLoading),
    };

    // Subscribe to shortcuts forwarded by native Rust WebView2 or mouse gestures
    const { boosts, updateSiteBoost } = useBoosts();
    const boostsRef = useRef(boosts);
    boostsRef.current = boosts;
    const updateSiteBoostRef = useRef(updateSiteBoost);
    updateSiteBoostRef.current = updateSiteBoost;

    useEffect(() => {
      const unsubIpc = api.on.shortcutTriggered((shortcutId) => {
        void runShortcutRef.current(shortcutId, 'web');
      });
      const unsubOpenCmdPalette = api.on.openCommandPalette?.(() => {
        setCommandPaletteOpen(true);
      });
      const unsubZapper = api.on.zapperSelected?.((payload) => {
        if (payload.origin && payload.selector) {
          const cur = boostsRef.current[payload.origin];
          const existing = cur?.hiddenSelectors ?? [];
          if (!existing.includes(payload.selector)) {
            const nextSelectors = payload.config?.hiddenSelectors
              ? Array.from(new Set([...existing, ...payload.config.hiddenSelectors]))
              : [...existing, payload.selector];
            void updateSiteBoostRef
              .current(
                payload.origin,
                {
                  enabled: true,
                  forceDark: cur?.forceDark ?? false,
                  fontScale: cur?.fontScale ?? 100,
                  sepiaTint: cur?.sepiaTint ?? false,
                  grayscale: cur?.grayscale ?? false,
                  hideImages: cur?.hideImages ?? false,
                  readerTint: cur?.readerTint ?? 'none',
                  customCss: cur?.customCss ?? '',
                  ...cur,
                  ...(payload.config ?? {}),
                  hiddenSelectors: nextSelectors,
                },
                payload.tabId
              )
              .catch(() => {});
          }
        }
      });
      const onCustomShortcut = (ev: Event) => {
        const id = (ev as CustomEvent<string>).detail;
        if (typeof id === 'string' && id) {
          void runShortcutRef.current(id);
        }
      };
      window.addEventListener('aether:run-shortcut', onCustomShortcut);
      return () => {
        unsubIpc();
        unsubOpenCmdPalette?.();
        unsubZapper?.();
        window.removeEventListener('aether:run-shortcut', onCustomShortcut);
      };
    }, [api, setCommandPaletteOpen]);

    const overridesRef = useRef(settings.shortcutOverrides);
    overridesRef.current = settings.shortcutOverrides;
    const comboToActionMap = useMemo(() => {
      const resolved = resolveEffectiveShortcuts(settings.shortcutOverrides);
      const map = new Map<string, ShortcutActionId>();
      for (const [actionId, combo] of Object.entries(resolved) as Array<
        [ShortcutActionId, string]
      >) {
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
          if (hasActiveFocusTrap()) {
            return;
          }
          const esc = escapeContextRef.current;
          if (
            esc.hasStaticOverlay ||
            esc.hasFullscreenChrome ||
            omniboxDropdownOpenRef.current ||
            esc.hasPrompt ||
            esc.hasSidebar ||
            esc.isLoading
          ) {
            e.preventDefault();
            dispatch('nav.escape');
          }
          return;
        }

        const target = e.target as HTMLElement | null;
        const isEditableTarget = Boolean(
          target &&
            (target.tagName === 'INPUT' ||
              target.tagName === 'TEXTAREA' ||
              target.tagName === 'SELECT' ||
              target.isContentEditable)
        );
        const isFunctionKey = /^F([1-9]|1[0-2])$/i.test(e.key);
        const isAltGraph =
          e.key === 'AltGraph' ||
          (Boolean(e.getModifierState?.('AltGraph')) && (ctrl || !e.altKey));
        if (isAltGraph) {
          return;
        }
        if (isEditableTarget && !isFunctionKey) {
          const editableAllowed =
            (ctrl &&
              !e.altKey &&
              ((!e.shiftKey &&
                (key === 'l' ||
                  key === 'k' ||
                  key === 't' ||
                  key === 'w' ||
                  key === 'n' ||
                  key === 'f' ||
                  key === 'r' ||
                  key === ',' ||
                  key === 'tab')) ||
                (e.shiftKey && key === 'tab'))) ||
            (e.altKey &&
              !ctrl &&
              !e.shiftKey &&
              (key === 'left' || key === 'right' || key === 'home' || key === 'd'));
          if (!editableAllowed) {
            return;
          }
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

        const hasOverride = (actionId: ShortcutActionId): boolean =>
          Boolean(
            overridesRef.current &&
              Object.prototype.hasOwnProperty.call(overridesRef.current, actionId)
          );

        // Secondary fixed/alias shortcuts that yield to explicit user shortcutOverrides
        if (e.key === 'F3') {
          const findAction: ShortcutActionId = e.shiftKey ? 'tools.findPrev' : 'tools.findNext';
          if (!hasOverride(findAction)) {
            e.preventDefault();
            dispatch(findAction);
            return;
          }
        }
        if (e.key === 'F5') {
          const reloadAction: ShortcutActionId = ctrl ? 'nav.hardReload' : 'nav.reload';
          if (!hasOverride(reloadAction)) {
            e.preventDefault();
            dispatch(reloadAction);
            return;
          }
        }
        if (e.key === 'F6' && !hasOverride('nav.focusOmnibox')) {
          e.preventDefault();
          dispatch('nav.focusOmnibox');
          return;
        }
        if (e.altKey && !ctrl && key === 'd' && !hasOverride('nav.focusOmnibox')) {
          e.preventDefault();
          dispatch('nav.focusOmnibox');
          return;
        }
        if (e.altKey && !ctrl && !e.shiftKey && /^[1-4]$/.test(e.key)) {
          const wsAction = `workspace.select-${e.key}` as ShortcutActionId;
          if (!hasOverride(wsAction)) {
            e.preventDefault();
            dispatch(wsAction);
            return;
          }
        }
        if (!ctrl) return;

        if (e.key === 'F4' && !hasOverride('tab.close')) {
          e.preventDefault();
          dispatch('tab.close');
        } else if (key === 'p' && e.shiftKey && !hasOverride('view.commandPalette')) {
          e.preventDefault();
          dispatch('view.commandPalette');
        } else if (key === 'i' && e.shiftKey && !hasOverride('tools.devTools')) {
          e.preventDefault();
          dispatch('tools.devTools');
        } else if (e.key === 'PageUp' && !hasOverride('tab.prev')) {
          e.preventDefault();
          dispatch('tab.prev');
        } else if (e.key === 'PageDown' && !hasOverride('tab.next')) {
          e.preventDefault();
          dispatch('tab.next');
        } else if (e.key === '+' && !hasOverride('view.zoomIn')) {
          e.preventDefault();
          dispatch('view.zoomIn');
        } else if (/^[1-9]$/.test(e.key)) {
          const tabAction = `tab.select-${e.key}` as ShortcutActionId;
          if (!hasOverride(tabAction)) {
            e.preventDefault();
            dispatch(tabAction);
          }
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

    return null;
  }
);
ShellShortcutController.displayName = 'ShellShortcutController';
