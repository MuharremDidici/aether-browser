import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_WORKSPACES } from '@shared/constants';
import type {
  Bookmark,
  DownloadItem,
  FindInPageResult,
  SiteBoostConfig,
  SplitViewState,
  Tab,
  TabFolder,
  TabGroup,
  TranslateStatePayload,
  WindowState,
  Workspace,
} from '@shared/types';
import type { SiteSecurityInfo } from '@shared/security-types';
import { normalizeBoostConfig } from '../../services/aetherClient';
import {
  getEssentialsTabs,
  getTodayTabs,
  getVisibleTabStripTabs,
  getWorkspacePinnedTabs,
  pruneClosedIslandDomains,
} from '../tabIslands';
import {
  collectDownloadNotifications,
  seedDownloadNotificationSets,
} from '../../utils/downloads';
import { isInternalUrl } from '../../utils/format';
import { normalizeTranslateUrlForMatch } from '../../utils/translate';
import { consumeInitialSnapshot } from '../bootSnapshot';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
import { reconcileTabsPreservingRefs } from '../tabSharing';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import {
  BookmarksActionsContext,
  BookmarksContext,
  DownloadsContext,
  FindResultContext,
  OverlayDispatchContext,
  SettingsCoreContext,
  SettingsDispatchContext,
  SiteSecurityContext,
  TabsCoreContext,
  TabsRefContext,
  TelemetryDispatchContext,
  TranslateStatesContext,
  WindowStateContext,
  useApi,
} from '../contexts';
import type {
  BookmarksActionsContextValue,
  BookmarksContextValue,
  DownloadsContextValue,
  FindResultContextValue,
  SiteSecurityContextValue,
  TabsCoreContextValue,
  TranslateStatesContextValue,
  WindowStateContextValue,
} from '../types';
import { normalizeShellSettings } from './SettingsProvider';

/**
 * Refreshes `SiteSecurityInfo` for the active tab/URL, clearing stale security state
 * immediately before IPC dispatch whenever the active tab or URL changes and never
 * retaining a previous tab's security state on lookup failure.
 */
export async function executeSiteSecurityRefresh(params: {
  tabId: string | null;
  url: string | null;
  lastTargetRef: { current: { tabId: string | null; url: string | null } };
  nextSeq: () => number;
  getCurrentSeq: () => number;
  isMounted: () => boolean;
  getSiteInfo: (url: string, tabId: string) => Promise<SiteSecurityInfo>;
  setSiteSecurity: React.Dispatch<React.SetStateAction<SiteSecurityInfo | null>>;
}): Promise<void> {
  const { tabId, url, lastTargetRef, nextSeq, getCurrentSeq, isMounted, getSiteInfo, setSiteSecurity } =
    params;
  const seq = nextSeq();
  const prev = lastTargetRef.current;
  const targetChanged = prev.tabId !== tabId || prev.url !== url;
  if (targetChanged) {
    lastTargetRef.current = { tabId, url };
    setSiteSecurity(null);
  }
  if (!tabId || !url) {
    setSiteSecurity(null);
    return;
  }
  try {
    const info = await getSiteInfo(url, tabId);
    if (isMounted() && getCurrentSeq() === seq) {
      setSiteSecurity(info);
    }
  } catch {
    if (isMounted() && getCurrentSeq() === seq) {
      if (targetChanged) {
        setSiteSecurity(null);
      } else {
        setSiteSecurity((prevSec) => (prevSec && prevSec.url === url ? prevSec : null));
      }
    }
  }
}

export const TabsProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext)!;
  const telemetryDispatch = useContext(TelemetryDispatchContext)!;
  const overlayDispatch = useContext(OverlayDispatchContext)!;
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
  tabsRef.current = tabs;
  const workspacesRef = useRef<Workspace[]>(workspaces);
  workspacesRef.current = workspaces;
  const activeWorkspaceIdRef = useRef<string>(activeWorkspaceId);
  activeWorkspaceIdRef.current = activeWorkspaceId;
  const activeTabIdRef = useRef<string | null>(activeTabId);
  activeTabIdRef.current = activeTabId;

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

  const lockedWorkspaceIds = useMemo(
    () => workspaces.filter((w) => Boolean(w.lockedByBiometric)).map((w) => w.id),
    [workspaces]
  );

  const lockedWorkspaceIdSet = useMemo(
    () => new Set(lockedWorkspaceIds),
    [lockedWorkspaceIds]
  );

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
  activeTabRef.current = activeTab;
  const workspaceTabsRef = useRef(workspaceTabs);
  workspaceTabsRef.current = workspaceTabs;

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

  // Initial bootstrap & IPC subscriptions for core browser state
  useEffect(() => {
    let mounted = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    async function fetchSnapshotWithRetry(): Promise<Awaited<ReturnType<typeof api.app.getSnapshot>>> {
      const delays = [200, 500];
      let lastErr: unknown = null;
      for (let attempt = 0; attempt <= delays.length; attempt++) {
        try {
          const prefetched = attempt === 0 ? consumeInitialSnapshot(api) : null;
          return await (prefetched ?? api.app.getSnapshot());
        } catch (err) {
          lastErr = err;
          if (!mounted || attempt >= delays.length) {
            throw err;
          }
          await new Promise<void>((resolve) => {
            retryTimer = setTimeout(() => {
              retryTimer = null;
              resolve();
            }, delays[attempt]);
          });
          if (!mounted) {
            throw err;
          }
        }
      }
      throw lastErr;
    }

    const settingsSeqRef = settingsDispatch.settingsPushedSeqRef;
    const shieldStatsSeqRef = telemetryDispatch.shieldStatsPushedSeqRef;

    async function bootstrap() {
      const startTabsEpoch = tabsEpochRef.current;
      const startGroupsEpoch = groupsEpochRef.current;
      const startFoldersEpoch = foldersEpochRef.current;
      const startWorkspacesListEpoch = workspacesListEpochRef.current;
      const startActiveWorkspaceEpoch = activeWorkspaceEpochRef.current;
      const startSplitEpoch = splitViewEpochRef.current;
      const startWindowEpoch = windowStateEpochRef.current;
      const startDownloadsEpoch = downloadsEpochRef.current;
      const startBookmarksEpoch = bookmarksEpochRef.current;
      const startSecSeq = secReqSeqRef.current;
      const startSettingsEpoch = settingsSeqRef?.current ?? 0;
      const startShieldEpoch = shieldStatsSeqRef?.current ?? 0;

      try {
        // Hydrate full shell snapshot in one IPC; auxiliary collections hydrate immediately
        // from `snapshot.bootstrap` when present and fall back cleanly when absent.
        const snapshot = await fetchSnapshotWithRetry();
        if (!mounted) return;
        bootstrapCoordinator?.publishSnapshot(snapshot);
        setBootstrapError(null);
        if (tabsEpochRef.current === startTabsEpoch) {
          const nextTabs = reconcileTabsPreservingRefs(tabsRef.current, snapshot.tabs);
          tabsRef.current = nextTabs;
          activeTabIdRef.current = snapshot.activeTabId;
          setTabs(nextTabs);
          setActiveTabId(snapshot.activeTabId);
          setTranslateStates((prev) => {
            const keys = Object.keys(prev);
            if (keys.length === 0) return prev;
            const openUrls = new Map(nextTabs.map((t) => [t.id, normalizeTranslateUrlForMatch(t.url)]));
            let changed = false;
            const next: Record<string, TranslateStatePayload> = {};
            for (const k of keys) {
              const entry = prev[k];
              const tabUrl = openUrls.get(k);
              if (!entry || tabUrl === undefined) {
                changed = true;
                continue;
              }
              if (entry.url && normalizeTranslateUrlForMatch(entry.url) !== tabUrl) {
                changed = true;
                continue;
              }
              next[k] = entry;
            }
            return changed ? next : prev;
          });
        }
        if (groupsEpochRef.current === startGroupsEpoch) {
          setTabGroups(snapshot.tabGroups);
        }
        if (snapshot.tabFolders && foldersEpochRef.current === startFoldersEpoch) {
          setTabFolders(snapshot.tabFolders);
        }
        if (workspacesListEpochRef.current === startWorkspacesListEpoch) {
          workspacesRef.current = snapshot.workspaces;
          setWorkspaces(snapshot.workspaces);
        }
        if (activeWorkspaceEpochRef.current === startActiveWorkspaceEpoch) {
          activeWorkspaceIdRef.current = snapshot.activeWorkspaceId;
          setActiveWorkspaceId(snapshot.activeWorkspaceId);
        }
        syncWorkspaceAndPrivateTheme(
          tabsRef.current,
          activeTabIdRef.current,
          workspacesRef.current,
          activeWorkspaceIdRef.current
        );
        if (splitViewEpochRef.current === startSplitEpoch) {
          setSplitView(snapshot.splitView);
        }
        if (windowStateEpochRef.current === startWindowEpoch) {
          setWindowState(snapshot.windowState);
        }
        setUncleanShutdown(Boolean(snapshot.uncleanShutdown));
        const startBoostsEpoch = settingsDispatch.boostsEpochRef?.current ?? 0;
        if (snapshot.activeSiteSecurity && secReqSeqRef.current === startSecSeq) {
          const snapActiveTab = snapshot.tabs.find(
            (t) => t.id === snapshot.activeTabId && t.workspaceId === snapshot.activeWorkspaceId
          );
          const secTarget = {
            tabId: snapActiveTab?.id ?? snapshot.activeTabId ?? null,
            url: snapActiveTab?.url ?? snapshot.activeSiteSecurity.url ?? null,
          };
          lastSecTargetRef.current = secTarget;
          hydratedSecTargetRef.current = secTarget;
          setActiveSiteSecurity(snapshot.activeSiteSecurity);
        }
        if (!settingsSeqRef || settingsSeqRef.current === startSettingsEpoch) {
          const normalizedSettings = normalizeShellSettings(snapshot.settings);
          langRef.current = normalizeLang(normalizedSettings.language);
          settingsDispatch.markSettingsHydrated?.();
          settingsDispatch.setSettings(normalizedSettings);
          settingsDispatch.syncAccentFromSettings(normalizedSettings);
        }
        if (!shieldStatsSeqRef || shieldStatsSeqRef.current === startShieldEpoch) {
          telemetryDispatch.setShieldStats(snapshot.shieldStats);
        }

        const boot = snapshot.bootstrap;

        if (Array.isArray(boot?.bookmarks)) {
          if (bookmarksEpochRef.current === startBookmarksEpoch) {
            setBookmarks(boot.bookmarks);
          }
        } else {
          api.bookmarks
            .list()
            .then((bms) => {
              if (mounted && bookmarksEpochRef.current === startBookmarksEpoch) {
                setBookmarks(bms);
              }
            })
            .catch((err) => {
              console.warn('[useBrowserStore] Failed to load bookmarks:', err);
            });
        }

        if (Array.isArray(boot?.downloads)) {
          if (downloadsEpochRef.current === startDownloadsEpoch) {
            if (!downloadsBootstrappedRef.current) {
              seedDownloadNotificationSets(
                boot.downloads,
                notifiedStartedIdsRef.current,
                notifiedTerminalIdsRef.current
              );
              downloadsBootstrappedRef.current = true;
            }
            setDownloads(boot.downloads);
          }
        } else {
          api.downloads
            .list()
            .then((dls) => {
              if (mounted && downloadsEpochRef.current === startDownloadsEpoch) {
                if (!downloadsBootstrappedRef.current) {
                  seedDownloadNotificationSets(
                    dls,
                    notifiedStartedIdsRef.current,
                    notifiedTerminalIdsRef.current
                  );
                  downloadsBootstrappedRef.current = true;
                }
                setDownloads(dls);
              }
            })
            .catch((err) => {
              console.warn('[useBrowserStore] Failed to load downloads:', err);
            });
        }

        if (boot?.boosts && typeof boot.boosts === 'object' && !Array.isArray(boot.boosts)) {
          if (
            !settingsDispatch.boostsEpochRef ||
            settingsDispatch.boostsEpochRef.current === startBoostsEpoch
          ) {
            const normalizedBoosts: Record<string, SiteBoostConfig> = {};
            for (const [origin, cfg] of Object.entries(boot.boosts)) {
              normalizedBoosts[origin] = normalizeBoostConfig(origin, cfg);
            }
            settingsDispatch.setBoosts(normalizedBoosts);
          }
        } else {
          api.boosts
            .list()
            .then((b) => {
              if (
                mounted &&
                (!settingsDispatch.boostsEpochRef ||
                  settingsDispatch.boostsEpochRef.current === startBoostsEpoch)
              ) {
                settingsDispatch.setBoosts(b);
              }
            })
            .catch((err) => {
              console.warn('[useBrowserStore] Failed to load site boosts:', err);
            });
        }
      } catch (err) {
        console.warn('[useBrowserStore] Bootstrap failed:', err);
        if (mounted) {
          bootstrapCoordinator?.publishSnapshot(null);
          setBootstrapError(
            err instanceof Error && err.message.trim()
              ? err.message
              : translateCached(langRef.current, 'common.actionFailed')
          );
        }
      } finally {
        if (mounted) setReady(true);
      }
    }

    // Subscribe to push events BEFORE initiating async snapshot fetches so live updates are never lost
    const unsubs = [
      api.on.tabsUpdated((payload) => {
        const prevTabsById = new Map(
          tabsRef.current.map((t) => [t.id, normalizeTranslateUrlForMatch(t.url)])
        );
        tabsEpochRef.current += 1;
        const nextTabs = reconcileTabsPreservingRefs(tabsRef.current, payload.tabs);
        tabsRef.current = nextTabs;
        activeTabIdRef.current = payload.activeTabId;
        setTabs(nextTabs);
        setActiveTabId(payload.activeTabId);
        if (payload.activeWorkspaceId) {
          activeWorkspaceEpochRef.current += 1;
          activeWorkspaceIdRef.current = payload.activeWorkspaceId;
          setActiveWorkspaceId(payload.activeWorkspaceId);
        }
        syncWorkspaceAndPrivateTheme(
          nextTabs,
          payload.activeTabId,
          workspacesRef.current,
          activeWorkspaceIdRef.current
        );
        setTranslateStates((prev) => {
          const keys = Object.keys(prev);
          if (keys.length === 0) return prev;
          const openUrls = new Map(
            nextTabs.map((t) => [t.id, normalizeTranslateUrlForMatch(t.url)])
          );
          let changed = false;
          const next: Record<string, TranslateStatePayload> = {};
          for (const k of keys) {
            const entry = prev[k];
            const nextUrl = openUrls.get(k);
            if (!entry || nextUrl === undefined) {
              changed = true;
              continue;
            }
            const prevUrl = prevTabsById.get(k);
            const urlChanged =
              (prevUrl !== undefined && prevUrl !== nextUrl) ||
              (Boolean(entry.url) && normalizeTranslateUrlForMatch(entry.url) !== nextUrl);
            if (urlChanged) {
              changed = true;
              continue;
            }
            next[k] = entry;
          }
          return changed ? next : prev;
        });
      }),
      api.on.groupsUpdated((groups) => {
        groupsEpochRef.current += 1;
        setTabGroups(groups);
      }),
      api.on.workspacesUpdated((payload) => {
        workspacesListEpochRef.current += 1;
        activeWorkspaceEpochRef.current += 1;
        workspacesRef.current = payload.workspaces;
        activeWorkspaceIdRef.current = payload.activeWorkspaceId;
        setWorkspaces(payload.workspaces);
        setActiveWorkspaceId(payload.activeWorkspaceId);
        // Keep activeTabId consistent with the newly active workspace (null when empty)
        const currentTabs = tabsRef.current;
        const prevActiveId = activeTabIdRef.current;
        const prevStillInWs =
          prevActiveId &&
          currentTabs.some(
            (t) => t.id === prevActiveId && t.workspaceId === payload.activeWorkspaceId
          );
        const nextActiveId = prevStillInWs
          ? prevActiveId
          : (currentTabs.find((t) => t.workspaceId === payload.activeWorkspaceId)?.id ?? null);
        activeTabIdRef.current = nextActiveId;
        setActiveTabId(nextActiveId);
        syncWorkspaceAndPrivateTheme(
          currentTabs,
          nextActiveId,
          payload.workspaces,
          payload.activeWorkspaceId
        );
      }),
      api.on.splitViewUpdated((state) => {
        splitViewEpochRef.current += 1;
        setSplitView(state);
      }),
      api.on.windowStateUpdated((state) => {
        windowStateEpochRef.current += 1;
        setWindowState(state);
      }),
      api.on.downloadsUpdated((d) => {
        downloadsEpochRef.current += 1;
        if (!downloadsBootstrappedRef.current) {
          seedDownloadNotificationSets(
            d,
            notifiedStartedIdsRef.current,
            notifiedTerminalIdsRef.current
          );
          downloadsBootstrappedRef.current = true;
          setDownloads(d);
          return;
        }
        const batch = collectDownloadNotifications(
          d,
          notifiedStartedIdsRef.current,
          notifiedTerminalIdsRef.current
        );
        if (batch.clearUnread) {
          setHasUnreadDownload(false);
        }
        if (batch.markUnread) {
          setHasUnreadDownload(true);
        }
        for (const ev of batch.events) {
          if (ev.type === 'started') {
            telemetryDispatch.showToast(
              translateCached(langRef.current, 'downloads.startedToast', {
                name: ev.item.filename,
              }),
              'info'
            );
          } else if (ev.type === 'completed') {
            telemetryDispatch.showToast(
              translateCached(langRef.current, 'downloads.completedToast', {
                name: ev.item.filename,
              }),
              'success'
            );
          } else if (ev.type === 'interrupted') {
            telemetryDispatch.showToast(
              translateCached(langRef.current, 'downloads.failedToast', {
                name: ev.item.filename,
              }),
              'error'
            );
          }
        }
        setDownloads(d);
      }),
      api.on.findInPageResult((r) => setFindResult(r)),
      api.on.translateState((payload) => {
        if (!payload?.tabId) return;
        setTranslateStates((prev) => {
          const existing = prev[payload.tabId];
          if (
            existing &&
            typeof existing.revision === 'number' &&
            typeof payload.revision === 'number' &&
            payload.revision < existing.revision
          ) {
            return prev;
          }
          const tab = tabsRef.current.find((t) => t.id === payload.tabId);
          if (
            tab &&
            payload.url &&
            normalizeTranslateUrlForMatch(payload.url) !==
              normalizeTranslateUrlForMatch(tab.url)
          ) {
            return prev;
          }
          return { ...prev, [payload.tabId]: payload };
        });
      }),
      ...(api.on.foldersUpdated
        ? [
            api.on.foldersUpdated((folders) => {
              foldersEpochRef.current += 1;
              setTabFolders(folders);
            }),
          ]
        : []),
    ];

    void bootstrap();

    return () => {
      mounted = false;
      if (retryTimer !== null) {
        clearTimeout(retryTimer);
        retryTimer = null;
      }
      unsubs.forEach((u) => u());
    };
  }, [
    api,
    bootstrapCoordinator,
    settingsDispatch,
    telemetryDispatch,
    syncWorkspaceAndPrivateTheme,
    bootstrapAttempt,
    langRef,
  ]);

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
      .catch(() => {});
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
    } catch {
      if (mountedRef.current && readerReqSeqRef.current === seq) {
        telemetryDispatch.showToast(translateCached(langRef.current, 'reader.unavailable'));
      }
    }
  }, [api, overlayDispatch, telemetryDispatch, langRef]);

  const openInternalPage = useCallback(
    async (page: string) => {
      try {
        const targetUrl = page.startsWith('aether://') ? page : `aether://${page}`;
        const existing = workspaceTabsRef.current.find((t) => t.url === targetUrl);
        if (existing) {
          await api.tabs.activate(existing.id);
        } else {
          await api.tabs.create({ url: targetUrl, activate: true });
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

  const downloadsValue = useMemo<DownloadsContextValue>(
    () => ({ downloads, hasUnreadDownload, clearUnreadDownload }),
    [downloads, hasUnreadDownload, clearUnreadDownload]
  );
  const windowStateValue = useMemo<WindowStateContextValue>(
    () => ({ windowState }),
    [windowState]
  );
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

  const coreValue = useMemo<TabsCoreContextValue>(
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
      activeTabId,
      activeTab,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      uncleanShutdown,
      bootstrapError,
      retryBootstrap,
      dismissCrashBanner,
      openInternalPage,
      toggleReaderMode,
      closeTabsToRight,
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
      activeTabId,
      activeTab,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      uncleanShutdown,
      bootstrapError,
      retryBootstrap,
      dismissCrashBanner,
      openInternalPage,
      toggleReaderMode,
      closeTabsToRight,
    ]
  );

  return (
    <DownloadsContext.Provider value={downloadsValue}>
      <WindowStateContext.Provider value={windowStateValue}>
        <SiteSecurityContext.Provider value={siteSecurityValue}>
          <BookmarksActionsContext.Provider value={bookmarksActionsValue}>
            <BookmarksContext.Provider value={bookmarksValue}>
              <FindResultContext.Provider value={findResultValue}>
                <TranslateStatesContext.Provider value={translateStatesValue}>
                  <TabsRefContext.Provider value={tabsRef}>
                    <TabsCoreContext.Provider value={coreValue}>{children}</TabsCoreContext.Provider>
                  </TabsRefContext.Provider>
                </TranslateStatesContext.Provider>
              </FindResultContext.Provider>
            </BookmarksContext.Provider>
          </BookmarksActionsContext.Provider>
        </SiteSecurityContext.Provider>
      </WindowStateContext.Provider>
    </DownloadsContext.Provider>
  );
};
