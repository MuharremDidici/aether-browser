import React, {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_WORKSPACES } from '@shared/constants';
import type {
  Bookmark,
  DownloadItem,
  FindInPageResult,
  SplitViewState,
  Tab,
  TabFolder,
  TabGroup,
  TranslateStatePayload,
  WindowState,
  Workspace,
} from '@shared/types';
import type { SiteSecurityInfo } from '@shared/security-types';
import {
  getEssentialsTabs,
  getTodayTabs,
  getVisibleTabStripTabs,
  getWorkspacePinnedTabs,
  pruneClosedIslandDomains,
} from '../tabIslands';
import { isInternalUrl } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
import { translateCached } from '../../i18n/localeCache';
import {
  ActiveTabContext,
  BookmarksActionsContext,
  BookmarksContext,
  DownloadsContext,
  FindResultContext,
  SettingsCoreContext,
  SiteSecurityContext,
  TabsActionsContext,
  TabsCoreContext,
  TabsListContext,
  TabsRefContext,
  TranslateStatesContext,
  WindowStateContext,
  useApi,
  useOverlayDispatch,
  useSettingsDispatch,
  useTelemetryDispatch,
} from '../contexts';
import {
  TabSelectorStoreContext,
  releaseTabSelectorStore,
  syncTabSelectorStore,
} from '../tabSelectorStore';
import type {
  ActiveTabContextValue,
  BookmarksActionsContextValue,
  BookmarksContextValue,
  DownloadsContextValue,
  FindResultContextValue,
  SiteSecurityContextValue,
  TabsActionsContextValue,
  TabsCoreContextValue,
  TabsListContextValue,
  TranslateStatesContextValue,
  WindowStateContextValue,
} from '../types';
import {
  SINGLETON_INTERNAL_HOSTS,
  executeSiteSecurityRefresh,
  getInternalPageHost,
} from './tabsProviderHelpers';
import {
  areHostFaviconMapsEqual,
  buildActiveTabSummary,
  buildHostFaviconMap,
  isActiveTabSummaryEqual,
  isWorkspaceSummaryEqual,
  type ActiveTabSummary,
  type HostFaviconMap,
  type WorkspaceSummary,
} from './tabsSummarySelectors';
import { useTabsSubscriptions } from './useTabsSubscriptions';

export { executeSiteSecurityRefresh } from './tabsProviderHelpers';

export const TabsProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useSettingsDispatch();
  const telemetryDispatch = useTelemetryDispatch();
  const overlayDispatch = useOverlayDispatch();
  const bootstrapCoordinator = useBootstrapCoordinator();
  const langRef = settingsDispatch.langRef;

  const [ready, setReady] = useState(false);
  const [bootstrapError, setBootstrapError] = useState<string | null>(null);
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [tabGroups, setTabGroups] = useState<TabGroup[]>([]);
  const [tabFolders, setTabFolders] = useState<TabFolder[]>([]);
  const [workspaces, setWorkspaces] = useState<Workspace[]>(DEFAULT_WORKSPACES);
  const [activeWorkspaceId, setActiveWorkspaceId] = useState<string>(
    DEFAULT_WORKSPACES[0]?.id ?? 'ws-default'
  );
  const [splitView, setSplitView] = useState<SplitViewState>({
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  });
  const [windowState, setWindowState] = useState<WindowState>({
    isMaximized: false,
    isFullScreen: false,
    isFocused: true,
    width: 1280,
    height: 800,
  });
  const [activeSiteSecurity, setActiveSiteSecurity] = useState<SiteSecurityInfo | null>(null);
  const [downloads, setDownloads] = useState<DownloadItem[]>([]);
  const [hasUnreadDownload, setHasUnreadDownload] = useState(false);
  const downloadsBootstrappedRef = useRef(false);
  const notifiedStartedIdsRef = useRef<Set<string>>(new Set());
  const notifiedTerminalIdsRef = useRef<Set<string>>(new Set());
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [findResult, setFindResult] = useState<FindInPageResult | null>(null);
  const [translateStates, setTranslateStates] = useState<Record<string, TranslateStatePayload>>({});
  const [uncleanShutdown, setUncleanShutdown] = useState(false);

  const tabsRef = useRef<Tab[]>(tabs);
  const workspacesRef = useRef<Workspace[]>(workspaces);
  const activeWorkspaceIdRef = useRef<string>(activeWorkspaceId);
  const activeTabIdRef = useRef<string | null>(activeTabId);

  useLayoutEffect(() => {
    tabsRef.current = tabs;
    workspacesRef.current = workspaces;
    activeWorkspaceIdRef.current = activeWorkspaceId;
    activeTabIdRef.current = activeTabId;
  }, [tabs, workspaces, activeWorkspaceId, activeTabId]);

  const syncWorkspaceAndPrivateTheme = useCallback(
    (
      nextTabs: Tab[],
      nextActiveTabId: string | null,
      nextWorkspaces: Workspace[],
      nextActiveWorkspaceId: string
    ) => {
      const ws = nextWorkspaces.find((w) => w.id === nextActiveWorkspaceId) ?? null;
      const tab =
        nextTabs.find(
          (t) => t.id === nextActiveTabId && t.workspaceId === nextActiveWorkspaceId
        ) ?? null;
      settingsDispatch.setWorkspaceThemeOverride(
        ws?.themeOverride,
        ws?.accentOverride,
        ws?.color
      );
      settingsDispatch.setPrivateModeOverride?.(Boolean(tab?.isPrivate || ws?.isPrivate));
    },
    [settingsDispatch]
  );

  const dismissCrashBanner = useCallback(() => setUncleanShutdown(false), []);
  const clearUnreadDownload = useCallback(() => setHasUnreadDownload(false), []);

  const refreshBookmarks = useCallback(async () => {
    const seq = ++bookmarksEpochRef.current;
    try {
      const list = await api.bookmarks.list();
      if (bookmarksEpochRef.current === seq) {
        setBookmarks(list);
      }
    } catch (err) {
      console.warn('[useBrowserStore] Failed to refresh bookmarks:', err);
      telemetryDispatch.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
    }
  }, [api, telemetryDispatch, langRef]);

  const activeTab = useMemo(
    () => tabs.find((t) => t.id === activeTabId && t.workspaceId === activeWorkspaceId) ?? null,
    [tabs, activeTabId, activeWorkspaceId]
  );

  const workspaceTabs = useMemo(
    () => tabs.filter((t) => t.workspaceId === activeWorkspaceId),
    [tabs, activeWorkspaceId]
  );

  const activeWorkspace = useMemo(
    () => workspaces.find((w) => w.id === activeWorkspaceId) ?? null,
    [workspaces, activeWorkspaceId]
  );

  const settingsCore = useContext(SettingsCoreContext);
  const tabStripScope: 'workspace' | 'unified' =
    settingsCore?.settings.tabStripScope === 'unified' ? 'unified' : 'workspace';
  const currentTabLayout = settingsCore?.settings.tabLayout;
  const settingsHydrated = Boolean(settingsCore?.hydrated);

  useEffect(() => {
    if (
      !settingsHydrated ||
      (currentTabLayout !== 'vertical' && currentTabLayout !== 'horizontal')
    ) {
      return;
    }
    if (typeof document !== 'undefined') {
      document.documentElement?.setAttribute('data-tab-layout', currentTabLayout);
    }
    try {
      if (typeof localStorage !== 'undefined') {
        localStorage.setItem('aether_tab_layout', currentTabLayout);
      }
    } catch (err) {
      logIgnoredError('TabsProvider.persistTabLayout', err);
    }
  }, [settingsHydrated, currentTabLayout]);

  const lockedWorkspaceIds = useMemo(
    () => workspaces.filter((w) => Boolean(w.lockedByBiometric)).map((w) => w.id),
    [workspaces]
  );

  const lockedWorkspaceIdSet = useMemo(() => new Set(lockedWorkspaceIds), [lockedWorkspaceIds]);

  const visibleTabs = useMemo(
    () =>
      getVisibleTabStripTabs(
        tabs,
        workspaces,
        activeWorkspaceId,
        tabStripScope,
        lockedWorkspaceIdSet
      ),
    [tabs, workspaces, activeWorkspaceId, tabStripScope, lockedWorkspaceIdSet]
  );

  const essentialsTabs = useMemo(
    () => getEssentialsTabs(tabs, workspaces, lockedWorkspaceIdSet),
    [tabs, workspaces, lockedWorkspaceIdSet]
  );

  const workspacePinnedTabs = useMemo(
    () => getWorkspacePinnedTabs(tabs, activeWorkspaceId),
    [tabs, activeWorkspaceId]
  );

  const todayTabs = useMemo(
    () => getTodayTabs(tabs, activeWorkspaceId),
    [tabs, activeWorkspaceId]
  );

  const activeTabRef = useRef(activeTab);
  const workspaceTabsRef = useRef(workspaceTabs);

  useLayoutEffect(() => {
    activeTabRef.current = activeTab;
    workspaceTabsRef.current = workspaceTabs;
  }, [activeTab, workspaceTabs]);

  const activeTabIdForSec = activeTab?.id ?? null;
  const activeTabUrlForSec = activeTab?.url ?? null;
  const secReqSeqRef = useRef(0);
  const lastSecTargetRef = useRef<{ tabId: string | null; url: string | null }>({
    tabId: null,
    url: null,
  });
  const hydratedSecTargetRef = useRef<{ tabId: string | null; url: string | null } | null>(null);
  const fallbackAutofillReqSeqRef = useRef(0);
  const autofillReqSeqRef = overlayDispatch.autofillReqSeqRef ?? fallbackAutofillReqSeqRef;
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const tabsEpochRef = useRef(0);
  const groupsEpochRef = useRef(0);
  const foldersEpochRef = useRef(0);
  const workspacesListEpochRef = useRef(0);
  const activeWorkspaceEpochRef = useRef(0);
  const splitViewEpochRef = useRef(0);
  const windowStateEpochRef = useRef(0);
  const downloadsEpochRef = useRef(0);
  const bookmarksEpochRef = useRef(0);
  const readerReqSeqRef = useRef(0);
  const [bootstrapAttempt, setBootstrapAttempt] = useState(0);

  const retryBootstrap = useCallback(() => {
    setBootstrapError(null);
    bootstrapCoordinator?.reset();
    setBootstrapAttempt((n) => n + 1);
  }, [bootstrapCoordinator]);

  const refreshSiteSecurity = useCallback(
    () =>
      executeSiteSecurityRefresh({
        tabId: activeTabIdForSec,
        url: activeTabUrlForSec,
        lastTargetRef: lastSecTargetRef,
        nextSeq: () => ++secReqSeqRef.current,
        getCurrentSeq: () => secReqSeqRef.current,
        isMounted: () => mountedRef.current,
        getSiteInfo: (url, tabId) => api.security.getSiteInfo(url, tabId),
        setSiteSecurity: setActiveSiteSecurity,
      }),
    [api, activeTabIdForSec, activeTabUrlForSec]
  );

  const epochs = useMemo(
    () => ({
      tabsEpochRef,
      groupsEpochRef,
      foldersEpochRef,
      workspacesListEpochRef,
      activeWorkspaceEpochRef,
      splitViewEpochRef,
      windowStateEpochRef,
      downloadsEpochRef,
      bookmarksEpochRef,
      secReqSeqRef,
    }),
    []
  );

  const refs = useMemo(
    () => ({
      tabsRef,
      workspacesRef,
      activeWorkspaceIdRef,
      activeTabIdRef,
      lastSecTargetRef,
      hydratedSecTargetRef,
      downloadsBootstrappedRef,
      notifiedStartedIdsRef,
      notifiedTerminalIdsRef,
    }),
    []
  );

  const setters = useMemo(
    () => ({
      setReady,
      setBootstrapError,
      setTabs,
      setActiveTabId,
      setTabGroups,
      setTabFolders,
      setWorkspaces,
      setActiveWorkspaceId,
      setSplitView,
      setWindowState,
      setActiveSiteSecurity,
      setDownloads,
      setHasUnreadDownload,
      setBookmarks,
      setFindResult,
      setTranslateStates,
      setUncleanShutdown,
    }),
    []
  );

  useTabsSubscriptions({
    api,
    bootstrapCoordinator,
    settingsDispatch,
    telemetryDispatch,
    bootstrapAttempt,
    epochs,
    refs,
    setters,
    syncWorkspaceAndPrivateTheme,
  });

  // Clear stale hover status bar text when activeTabId changes or navigates to aether://
  useEffect(() => {
    telemetryDispatch.setStatusBarText('');
  }, [activeTabId, telemetryDispatch]);

  useEffect(() => {
    if (activeTabUrlForSec && isInternalUrl(activeTabUrlForSec)) {
      telemetryDispatch.setStatusBarText('');
    }
  }, [activeTabUrlForSec, telemetryDispatch]);

  // Refresh site security info, clear stale reader overlay, and update autofill state when active tab ID or URL changes
  useEffect(() => {
    let active = true;
    readerReqSeqRef.current += 1;
    if (overlayDispatch.readerContentRef.current) {
      overlayDispatch.setReaderContent(null);
    }
    if (!activeTabIdForSec || !activeTabUrlForSec) {
      if (lastSecTargetRef.current.tabId !== null || lastSecTargetRef.current.url !== null) {
        void refreshSiteSecurity();
      }
      overlayDispatch.setAutofillState(null);
      return;
    }
    const hydratedSec = hydratedSecTargetRef.current;
    if (
      hydratedSec &&
      hydratedSec.tabId === activeTabIdForSec &&
      hydratedSec.url === activeTabUrlForSec
    ) {
      hydratedSecTargetRef.current = null;
    } else {
      void refreshSiteSecurity();
    }
    const seq = ++autofillReqSeqRef.current;
    api.vault
      .getAutofillState(activeTabIdForSec)
      .then((st) => {
        if (active && autofillReqSeqRef.current === seq) {
          overlayDispatch.setAutofillState(st);
        }
      })
      .catch((err) => {
        logIgnoredError('TabsProvider.getAutofillState', err);
      });
    return () => {
      active = false;
    };
  }, [
    activeTabIdForSec,
    activeTabUrlForSec,
    refreshSiteSecurity,
    api,
    overlayDispatch,
    autofillReqSeqRef,
  ]);

  useEffect(() => {
    pruneClosedIslandDomains(tabs);
  }, [tabs]);

  const toggleReaderMode = useCallback(async () => {
    if (overlayDispatch.readerContentRef.current) {
      readerReqSeqRef.current += 1;
      overlayDispatch.setReaderContent(null);
      return;
    }
    const currentTab = activeTabRef.current;
    if (!currentTab || currentTab.url.startsWith('aether://')) {
      telemetryDispatch.showToast(translateCached(langRef.current, 'reader.webOnly'));
      return;
    }
    const seq = ++readerReqSeqRef.current;
    const tabIdAtStart = currentTab.id;
    const urlAtStart = currentTab.url;
    try {
      const content = await api.tabs.getReaderContent(currentTab.id);
      if (
        !mountedRef.current ||
        readerReqSeqRef.current !== seq ||
        activeTabRef.current?.id !== tabIdAtStart ||
        activeTabRef.current?.url !== urlAtStart
      ) {
        return;
      }
      if (content) {
        overlayDispatch.setReaderContent(content);
      } else {
        telemetryDispatch.showToast(translateCached(langRef.current, 'reader.extractFailed'));
      }
    } catch (err) {
      logIgnoredError('TabsProvider.toggleReaderMode', err);
      if (mountedRef.current && readerReqSeqRef.current === seq) {
        telemetryDispatch.showToast(translateCached(langRef.current, 'reader.unavailable'));
      }
    }
  }, [api, overlayDispatch, telemetryDispatch, langRef]);

  const openInternalPage = useCallback(
    async (page: string) => {
      try {
        const targetUrl = page.startsWith('aether://') ? page : `aether://${page}`;
        const targetHost = getInternalPageHost(targetUrl);
        if (targetHost === 'newtab') {
          await api.tabs.create({ url: targetUrl, activate: true });
        } else if (targetHost && SINGLETON_INTERNAL_HOSTS.has(targetHost)) {
          const existing = workspaceTabsRef.current.find(
            (t) => getInternalPageHost(t.url) === targetHost
          );
          if (existing) {
            if (existing.url !== targetUrl) {
              await api.tabs.navigate(existing.id, targetUrl);
            }
            await api.tabs.activate(existing.id);
          } else {
            await api.tabs.create({ url: targetUrl, activate: true });
          }
        } else {
          const existing = workspaceTabsRef.current.find((t) => t.url === targetUrl);
          if (existing) {
            await api.tabs.activate(existing.id);
          } else {
            await api.tabs.create({ url: targetUrl, activate: true });
          }
        }
        overlayDispatch.setActivePopover('none');
        overlayDispatch.setCommandPaletteOpen(false);
      } catch (err) {
        console.warn('[useBrowserStore] Failed to open internal page:', page, err);
        telemetryDispatch.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
      }
    },
    [api, overlayDispatch, telemetryDispatch, langRef]
  );

  const closeTabsToRight = useCallback(
    async (tabId: string) => {
      try {
        return await api.tabs.closeToRight(tabId);
      } catch (err) {
        console.warn('[useBrowserStore] Failed to close tabs to right:', err);
        telemetryDispatch.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return 0;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const prevWorkspaceSummaryRef = useRef<WorkspaceSummary | null>(null);
  const workspaceSummary = useMemo<WorkspaceSummary>(() => {
    const candidate: WorkspaceSummary = {
      activeWorkspaceId,
      activeWorkspace,
      workspaces,
      lockedWorkspaceIds,
      tabStripScope,
    };
    const prev = prevWorkspaceSummaryRef.current;
    if (prev && isWorkspaceSummaryEqual(prev, candidate)) return prev;
    return candidate;
  }, [activeWorkspaceId, activeWorkspace, workspaces, lockedWorkspaceIds, tabStripScope]);

  const prevActiveTabSummaryRef = useRef<ActiveTabSummary | null>(null);
  const activeTabSummary = useMemo<ActiveTabSummary | null>(() => {
    const candidate = buildActiveTabSummary(activeTab);
    if (isActiveTabSummaryEqual(prevActiveTabSummaryRef.current, candidate)) {
      return prevActiveTabSummaryRef.current;
    }
    return candidate;
  }, [activeTab]);

  const prevFaviconMapRef = useRef<HostFaviconMap>({});
  const hostFaviconMap = useMemo<HostFaviconMap>(() => {
    const candidate = buildHostFaviconMap(tabs);
    if (areHostFaviconMapsEqual(prevFaviconMapRef.current, candidate)) {
      return prevFaviconMapRef.current;
    }
    return candidate;
  }, [tabs]);

  useLayoutEffect(() => {
    prevWorkspaceSummaryRef.current = workspaceSummary;
    prevActiveTabSummaryRef.current = activeTabSummary;
    prevFaviconMapRef.current = hostFaviconMap;
  }, [workspaceSummary, activeTabSummary, hostFaviconMap]);

  const downloadsValue = useMemo<DownloadsContextValue>(
    () => ({ downloads, hasUnreadDownload, clearUnreadDownload }),
    [downloads, hasUnreadDownload, clearUnreadDownload]
  );
  const windowStateValue = useMemo<WindowStateContextValue>(() => ({ windowState }), [windowState]);
  const siteSecurityValue = useMemo<SiteSecurityContextValue>(
    () => ({ activeSiteSecurity, refreshSiteSecurity }),
    [activeSiteSecurity, refreshSiteSecurity]
  );
  const bookmarksValue = useMemo<BookmarksContextValue>(
    () => ({ bookmarks, refreshBookmarks }),
    [bookmarks, refreshBookmarks]
  );
  const bookmarksActionsValue = useMemo<BookmarksActionsContextValue>(
    () => ({ refreshBookmarks }),
    [refreshBookmarks]
  );
  const findResultValue = useMemo<FindResultContextValue>(() => ({ findResult }), [findResult]);
  const translateStatesValue = useMemo<TranslateStatesContextValue>(
    () => ({ translateStates }),
    [translateStates]
  );
  const tabsActionsValue = useMemo<TabsActionsContextValue>(
    () => ({
      retryBootstrap,
      dismissCrashBanner,
      openInternalPage,
      toggleReaderMode,
      closeTabsToRight,
    }),
    [retryBootstrap, dismissCrashBanner, openInternalPage, toggleReaderMode, closeTabsToRight]
  );
  const activeTabValue = useMemo<ActiveTabContextValue>(
    () => ({ activeTabId, activeTab }),
    [activeTabId, activeTab]
  );
  const tabsListValue = useMemo<TabsListContextValue>(
    () => ({
      ready,
      tabs,
      workspaceTabs,
      visibleTabs,
      essentialsTabs,
      workspacePinnedTabs,
      todayTabs,
      tabFolders,
      tabStripScope,
      lockedWorkspaceIds,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      uncleanShutdown,
      bootstrapError,
    }),
    [
      ready,
      tabs,
      workspaceTabs,
      visibleTabs,
      essentialsTabs,
      workspacePinnedTabs,
      todayTabs,
      tabFolders,
      tabStripScope,
      lockedWorkspaceIds,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      uncleanShutdown,
      bootstrapError,
    ]
  );
  const storeOwnerRef = useRef<symbol | null>(null);
  useLayoutEffect(() => {
    const owner = (storeOwnerRef.current ??= Symbol('TabsProvider'));
    syncTabSelectorStore(owner, {
      ready,
      tabs,
      workspaceTabs,
      visibleTabs,
      essentialsTabs,
      workspacePinnedTabs,
      todayTabs,
      tabGroups,
      tabFolders,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      lockedWorkspaceIds,
      tabStripScope,
      activeTabId,
      activeTab,
      activeSiteSecurity,
      splitView,
      uncleanShutdown,
      bootstrapError,
      workspaceSummary,
      activeTabSummary,
      hostFaviconMap,
    });
  }, [
    ready,
    tabs,
    workspaceTabs,
    visibleTabs,
    essentialsTabs,
    workspacePinnedTabs,
    todayTabs,
    tabGroups,
    tabFolders,
    workspaces,
    activeWorkspaceId,
    activeWorkspace,
    lockedWorkspaceIds,
    tabStripScope,
    activeTabId,
    activeTab,
    activeSiteSecurity,
    splitView,
    uncleanShutdown,
    bootstrapError,
    workspaceSummary,
    activeTabSummary,
    hostFaviconMap,
  ]);

  useEffect(() => {
    return () => {
      if (storeOwnerRef.current) {
        releaseTabSelectorStore(storeOwnerRef.current);
      }
    };
  }, []);

  const coreValue = useMemo<TabsCoreContextValue>(
    () => ({ ...tabsListValue, ...activeTabValue, ...tabsActionsValue }),
    [tabsListValue, activeTabValue, tabsActionsValue]
  );

  return (
    <TabSelectorStoreContext.Provider value={true}>
      <DownloadsContext.Provider value={downloadsValue}>
        <WindowStateContext.Provider value={windowStateValue}>
          <SiteSecurityContext.Provider value={siteSecurityValue}>
            <BookmarksActionsContext.Provider value={bookmarksActionsValue}>
              <BookmarksContext.Provider value={bookmarksValue}>
                <FindResultContext.Provider value={findResultValue}>
                  <TranslateStatesContext.Provider value={translateStatesValue}>
                    <TabsRefContext.Provider value={tabsRef}>
                      <TabsActionsContext.Provider value={tabsActionsValue}>
                        <TabsListContext.Provider value={tabsListValue}>
                          <ActiveTabContext.Provider value={activeTabValue}>
                            <TabsCoreContext.Provider value={coreValue}>
                              {children}
                            </TabsCoreContext.Provider>
                          </ActiveTabContext.Provider>
                        </TabsListContext.Provider>
                      </TabsActionsContext.Provider>
                    </TabsRefContext.Provider>
                  </TranslateStatesContext.Provider>
                </FindResultContext.Provider>
              </BookmarksContext.Provider>
            </BookmarksActionsContext.Provider>
          </SiteSecurityContext.Provider>
        </WindowStateContext.Provider>
      </DownloadsContext.Provider>
    </TabSelectorStoreContext.Provider>
  );
};
