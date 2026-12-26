import React, { useCallback, useContext, useEffect, useMemo, useRef } from 'react';
import {
  eventToKeyCombo,
  resolveEffectiveShortcuts,
  type ShortcutActionId,
} from '@shared/shortcuts';
import type { SplitLayoutPreset } from '@shared/types';
import { normalizeBoostConfig } from '../services/aetherClient';
import {
  SettingsDispatchContext,
  useActiveTab,
  useApi,
  useBookmarksActions,
  useCapabilities,
  useFindBarState,
  useGlanceState,
  useModalOverlayState,
  useOmniboxOverlayDispatch,
  useOverlayActions,
  usePermissionPrompt,
  usePopoverState,
  useSettingsCore,
  useSidebarApp,
  useSidebarState,
  useTabsActions,
  useTabsList,
  useTabsRef,
  useToast,
  useWindowState,
} from '../store/useBrowserStore';
import { hasActiveFocusTrap } from '../hooks/useFocusTrap';
import { useLatestRef } from '../hooks/useLatestRef';
import { useI18n } from '../i18n';
import { isSplitViewShowingForTab } from '../utils/splitView';
import { executeShortcutAction, type ShortcutShellState } from './shortcutRunner';

export interface ShellShortcutControllerProps {
  fullscreenChromeRevealed?: boolean;
  onDismissFullscreenChrome?: () => void;
}

/** Browser-chrome actions allowed to fire inside focused editable targets regardless of keybinding. */
const EDITABLE_ALLOWED_ACTIONS: ReadonlySet<ShortcutActionId> = new Set([
  'nav.focusOmnibox',
  'view.commandPalette',
  'tab.new',
  'tab.close',
  'tab.reopen',
  'tab.next',
  'tab.prev',
  'tab.search',
  'window.new',
  'tools.findInPage',
  'tools.findNext',
  'tools.findPrev',
  'nav.reload',
  'nav.hardReload',
  'nav.back',
  'nav.forward',
  'nav.home',
  'app.settings',
  'window.fullscreen',
  'tools.devTools',
]);

function hasScopedSearchSurface(target: HTMLElement | null, activeTabUrl?: string): boolean {
  if (target?.closest?.('[data-aether-scoped-search="true"]')) {
    return true;
  }
  if (
    activeTabUrl?.toLowerCase().startsWith('aether://vault') &&
    typeof document !== 'undefined' &&
    Boolean(document.querySelector('[data-aether-scoped-search="true"]'))
  ) {
    return true;
  }
  return false;
}

/** Isolated shortcut & keydown dispatcher using TabsRefContext and BookmarksActionsContext. */
export const ShellShortcutController: React.FC<ShellShortcutControllerProps> = React.memo(
  ({ fullscreenChromeRevealed = false, onDismissFullscreenChrome }) => {
    const api = useApi();
    const capabilities = useCapabilities();
    const { settings } = useSettingsCore();
    const settingsDispatch = useContext(SettingsDispatchContext);
    const { windowState } = useWindowState();
    const { activeTabId } = useActiveTab();
    const { workspaces, activeWorkspaceId, splitView } = useTabsList();
    const { toggleReaderMode, openInternalPage } = useTabsActions();
    const tabsRef = useTabsRef();
    const { refreshBookmarks } = useBookmarksActions();
    const refreshBookmarksRef = useLatestRef(refreshBookmarks);
    const { omniboxDropdownOpenRef } = useOmniboxOverlayDispatch();
    const {
      sidebarPanel,
      setSidebarPanel,
      glassDrawerOpen = false,
      setGlassDrawerOpen,
    } = useSidebarState();
    const { activePopover, setActivePopover } = usePopoverState();
    const {
      commandPaletteOpen,
      clearDataModalOpen,
      zenMode,
      visualSwitcherOpen,
      qrModalOpen,
      regionCaptureOpen,
      readerContent,
      tabContextMenu,
    } = useModalOverlayState();
    const { findBarOpen, setFindBarOpen } = useFindBarState();
    const {
      setZenMode,
      setVisualSwitcherOpen,
      focusOmnibox,
      setCommandPaletteOpen,
      setClearDataModalOpen,
      closeAllOverlays,
    } = useOverlayActions();
    const { glance, openGlance, closeGlance } = useGlanceState();
    const { showToast } = useToast();
    const { currentPrompt, respondPermissionPrompt } = usePermissionPrompt();
    const { sidebarAppState, closeSidebarApp } = useSidebarApp();
    const { t } = useI18n();

    const findBarOpenRef = useLatestRef(findBarOpen);
    const lastSidebarPanelRef = useRef<Exclude<typeof sidebarPanel, 'none'>>('ai');
    useEffect(() => {
      if (sidebarPanel !== 'none') {
        lastSidebarPanelRef.current = sidebarPanel;
      }
    }, [sidebarPanel]);
    const tRef = useLatestRef(t);
    const onDismissFullscreenChromeRef = useLatestRef(onDismissFullscreenChrome);
    const settingsDispatchRef = useLatestRef(settingsDispatch);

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
      tabContextMenu !== null ||
      Boolean(glance?.open);

    const rawChromeStyle = settings.chromeStyle ?? 'island';
    const effectiveChromeStyle =
      settings.tabLayout === 'horizontal' && rawChromeStyle === 'spatial'
        ? 'island'
        : rawChromeStyle;

    const splitViewShowing = isSplitViewShowingForTab(splitView, activeTabId);

    const shellState: ShortcutShellState = {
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
      defaultZoomFactor: settings.defaultZoomFactor ?? 1,
    };
    const shellStateRef = useLatestRef(shellState);

    const runShortcut = useCallback(
      async (shortcutId: string, source: 'chrome' | 'web' = 'chrome') => {
        const tr = tRef.current;
        try {
          await executeShortcutAction(shortcutId, {
            api,
            state: shellStateRef.current,
            allTabs: tabsRef.current ?? [],
            tr,
            source,
            omniboxDropdownOpen: omniboxDropdownOpenRef.current,
            lastSidebarPanel: lastSidebarPanelRef.current,
            onDismissFullscreenChrome: onDismissFullscreenChromeRef.current,
            refreshBookmarks: refreshBookmarksRef.current,
            focusOmnibox,
            setActivePopover,
            setCommandPaletteOpen,
            setFindBarOpen,
            findBarOpen: findBarOpenRef.current,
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
          });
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

    const runShortcutRef = useLatestRef(runShortcut);

    const escapeContextRef = useLatestRef({
      hasStaticOverlay,
      hasFullscreenChrome: windowState.isFullScreen && fullscreenChromeRevealed,
      hasPrompt: Boolean(currentPrompt),
      hasSidebar: sidebarPanel !== 'none' || Boolean(sidebarAppState.open),
      activeTabId,
      activeWorkspaceId,
    });

    // Subscribe to shortcuts forwarded by native Rust WebView2 or mouse gestures.
    // On `zapperSelected`, Rust has already persisted and applied CSS, so only reconcile local state.
    useEffect(() => {
      const unsubIpc = api.on.shortcutTriggered((shortcutId) => {
        void runShortcutRef.current(shortcutId, 'web');
      });
      const unsubOpenCmdPalette = api.on.openCommandPalette?.(() => {
        setCommandPaletteOpen(true);
      });
      const unsubZapper = api.on.zapperSelected?.((payload) => {
        if (!payload.origin || !payload.selector || !settingsDispatchRef.current) return;
        const dispatch = settingsDispatchRef.current;
        if (dispatch.boostsEpochRef) {
          dispatch.boostsEpochRef.current += 1;
        }
        dispatch.setBoosts((prev) => {
          const cur = prev[payload.origin];
          const existing = cur?.hiddenSelectors ?? [];
          if (existing.includes(payload.selector) && !payload.config) {
            return prev;
          }
          const nextSelectors = payload.config?.hiddenSelectors
            ? Array.from(new Set([...existing, ...payload.config.hiddenSelectors]))
            : Array.from(new Set([...existing, payload.selector]));
          const merged = normalizeBoostConfig(payload.origin, {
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
          });
          return { ...prev, [payload.origin]: merged };
        });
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

    const overridesRef = useLatestRef(settings.shortcutOverrides);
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
    const comboToActionMapRef = useLatestRef(comboToActionMap);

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
          const activeTabForEsc = (tabsRef.current ?? []).find(
            (tab) => tab.id === esc.activeTabId && tab.workspaceId === esc.activeWorkspaceId
          );
          if (
            esc.hasStaticOverlay ||
            esc.hasFullscreenChrome ||
            omniboxDropdownOpenRef.current ||
            esc.hasPrompt ||
            esc.hasSidebar ||
            Boolean(activeTabForEsc?.isLoading)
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

        const hasOverride = (actionId: ShortcutActionId): boolean =>
          Boolean(
            overridesRef.current &&
              Object.prototype.hasOwnProperty.call(overridesRef.current, actionId)
          );

        const combo = eventToKeyCombo(e);
        const mappedAction = combo ? comboToActionMapRef.current.get(combo) : undefined;
        const hasModifierOrFn = ctrl || e.altKey || isFunctionKey;

        if (mappedAction) {
          // Let scoped internal search surfaces (e.g. VaultPage) handle bare Ctrl+K directly;
          // Command Palette remains reachable via Ctrl+Shift+P, button, or custom bindings.
          if (mappedAction === 'view.commandPalette' && combo === 'Ctrl+K') {
            const esc = escapeContextRef.current;
            const activeTab = (tabsRef.current ?? []).find(
              (tab) => tab.id === esc.activeTabId && tab.workspaceId === esc.activeWorkspaceId
            );
            if (hasScopedSearchSurface(target, activeTab?.url)) {
              return;
            }
          }

          if (!isEditableTarget || (hasModifierOrFn && EDITABLE_ALLOWED_ACTIONS.has(mappedAction))) {
            e.preventDefault();
            dispatch(mappedAction);
            return;
          }
          return;
        }

        if (isEditableTarget && !isFunctionKey) {
          if (e.altKey && !ctrl && !e.shiftKey && key === 'd' && !hasOverride('nav.focusOmnibox')) {
            e.preventDefault();
            dispatch('nav.focusOmnibox');
            return;
          }
          if (ctrl && e.shiftKey && !e.altKey && key === 'p' && !hasOverride('view.commandPalette')) {
            e.preventDefault();
            dispatch('view.commandPalette');
            return;
          }
          return;
        }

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

        if (e.key === 'F4' && !e.altKey && !e.shiftKey && !hasOverride('tab.close')) {
          e.preventDefault();
          dispatch('tab.close');
        } else if (key === 'p' && e.shiftKey && !hasOverride('view.commandPalette')) {
          e.preventDefault();
          dispatch('view.commandPalette');
        } else if (key === 'i' && e.shiftKey && !hasOverride('tools.devTools')) {
          e.preventDefault();
          dispatch('tools.devTools');
        } else if (e.key === 'PageUp' && !e.altKey && !e.shiftKey && !hasOverride('tab.prev')) {
          e.preventDefault();
          dispatch('tab.prev');
        } else if (e.key === 'PageDown' && !e.altKey && !e.shiftKey && !hasOverride('tab.next')) {
          e.preventDefault();
          dispatch('tab.next');
        } else if (e.key === '+' && !hasOverride('view.zoomIn')) {
          e.preventDefault();
          dispatch('view.zoomIn');
        } else if (/^[1-9]$/.test(e.key) && !e.altKey && !e.shiftKey) {
          const tabAction = `tab.select-${e.key}` as ShortcutActionId;
          if (!hasOverride(tabAction)) {
            e.preventDefault();
            dispatch(tabAction);
          }
        }
      };

      window.addEventListener('keydown', onKeyDown);
      return () => window.removeEventListener('keydown', onKeyDown);
    }, [omniboxDropdownOpenRef, tabsRef]);

    // Global mouse side back/forward buttons inside chrome UI (ignored while a modal focus trap is active)
    useEffect(() => {
      const onMouseUpSide = (e: MouseEvent) => {
        if (hasActiveFocusTrap()) return;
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
