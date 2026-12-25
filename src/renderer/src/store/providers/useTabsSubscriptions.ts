import { useEffect, type Dispatch, type MutableRefObject, type SetStateAction } from 'react';
import type { AetherAPI } from '@shared/ipc';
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
  collectDownloadNotifications,
  seedDownloadNotificationSets,
} from '../../utils/downloads';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { BootstrapCoordinator } from '../bootstrapCoordinator';
import { reconcileTabsPreservingRefs } from '../tabSharing';
import type { SettingsInternalDispatch, TelemetryInternalDispatch } from '../types';
import { normalizeShellSettings } from './SettingsProvider';
import {
  fetchSnapshotWithRetry,
  hydrateAuxiliaryBootstrapCollections,
} from './tabsBootstrapHydration';
import {
  applyTranslateStateUpdate,
  buildNormalizedTabUrlMap,
  pruneTranslateStates,
  resolveActiveTabForWorkspace,
} from './tabsProviderHelpers';

export interface TabsEpochRefs {
  tabsEpochRef: MutableRefObject<number>;
  groupsEpochRef: MutableRefObject<number>;
  foldersEpochRef: MutableRefObject<number>;
  workspacesListEpochRef: MutableRefObject<number>;
  activeWorkspaceEpochRef: MutableRefObject<number>;
  splitViewEpochRef: MutableRefObject<number>;
  windowStateEpochRef: MutableRefObject<number>;
  downloadsEpochRef: MutableRefObject<number>;
  bookmarksEpochRef: MutableRefObject<number>;
  secReqSeqRef: MutableRefObject<number>;
}

export interface TabsStateRefs {
  tabsRef: MutableRefObject<Tab[]>;
  workspacesRef: MutableRefObject<Workspace[]>;
  activeWorkspaceIdRef: MutableRefObject<string>;
  activeTabIdRef: MutableRefObject<string | null>;
  lastSecTargetRef: MutableRefObject<{ tabId: string | null; url: string | null }>;
  hydratedSecTargetRef: MutableRefObject<{ tabId: string | null; url: string | null } | null>;
  downloadsBootstrappedRef: MutableRefObject<boolean>;
  notifiedStartedIdsRef: MutableRefObject<Set<string>>;
  notifiedTerminalIdsRef: MutableRefObject<Set<string>>;
}

export interface TabsSetters {
  setReady: Dispatch<SetStateAction<boolean>>;
  setBootstrapError: Dispatch<SetStateAction<string | null>>;
  setTabs: Dispatch<SetStateAction<Tab[]>>;
  setActiveTabId: Dispatch<SetStateAction<string | null>>;
  setTabGroups: Dispatch<SetStateAction<TabGroup[]>>;
  setTabFolders: Dispatch<SetStateAction<TabFolder[]>>;
  setWorkspaces: Dispatch<SetStateAction<Workspace[]>>;
  setActiveWorkspaceId: Dispatch<SetStateAction<string>>;
  setSplitView: Dispatch<SetStateAction<SplitViewState>>;
  setWindowState: Dispatch<SetStateAction<WindowState>>;
  setActiveSiteSecurity: Dispatch<SetStateAction<SiteSecurityInfo | null>>;
  setDownloads: Dispatch<SetStateAction<DownloadItem[]>>;
  setHasUnreadDownload: Dispatch<SetStateAction<boolean>>;
  setBookmarks: Dispatch<SetStateAction<Bookmark[]>>;
  setFindResult: Dispatch<SetStateAction<FindInPageResult | null>>;
  setTranslateStates: Dispatch<SetStateAction<Record<string, TranslateStatePayload>>>;
  setUncleanShutdown: Dispatch<SetStateAction<boolean>>;
}

export interface UseTabsSubscriptionsParams {
  api: AetherAPI;
  bootstrapCoordinator: BootstrapCoordinator | null;
  settingsDispatch: SettingsInternalDispatch;
  telemetryDispatch: TelemetryInternalDispatch;
  bootstrapAttempt: number;
  epochs: TabsEpochRefs;
  refs: TabsStateRefs;
  setters: TabsSetters;
  syncWorkspaceAndPrivateTheme: (
    nextTabs: Tab[],
    nextActiveTabId: string | null,
    nextWorkspaces: Workspace[],
    nextActiveWorkspaceId: string
  ) => void;
}

/**
 * Registers core browser push subscriptions BEFORE initiating cold-start snapshot
 * hydration so live IPC updates arriving mid-bootstrap are never lost.
 */
export function useTabsSubscriptions({
  api,
  bootstrapCoordinator,
  settingsDispatch,
  telemetryDispatch,
  bootstrapAttempt,
  epochs,
  refs,
  setters,
  syncWorkspaceAndPrivateTheme,
}: UseTabsSubscriptionsParams): void {
  const langRef = settingsDispatch.langRef;

  useEffect(() => {
    let mounted = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    const settingsSeqRef = settingsDispatch.settingsPushedSeqRef;
    const shieldStatsSeqRef = telemetryDispatch.shieldStatsPushedSeqRef;

    async function bootstrap() {
      const startTabsEpoch = epochs.tabsEpochRef.current;
      const startGroupsEpoch = epochs.groupsEpochRef.current;
      const startFoldersEpoch = epochs.foldersEpochRef.current;
      const startWorkspacesListEpoch = epochs.workspacesListEpochRef.current;
      const startActiveWorkspaceEpoch = epochs.activeWorkspaceEpochRef.current;
      const startSplitEpoch = epochs.splitViewEpochRef.current;
      const startWindowEpoch = epochs.windowStateEpochRef.current;
      const startDownloadsEpoch = epochs.downloadsEpochRef.current;
      const startBookmarksEpoch = epochs.bookmarksEpochRef.current;
      const startSecSeq = epochs.secReqSeqRef.current;
      const startSettingsEpoch = settingsSeqRef?.current ?? 0;
      const startShieldEpoch = shieldStatsSeqRef?.current ?? 0;

      try {
        const snapshot = await fetchSnapshotWithRetry(
          api,
          () => mounted,
          (timer) => {
            retryTimer = timer;
          }
        );
        if (!mounted) return;
        bootstrapCoordinator?.publishSnapshot(snapshot);
        setters.setBootstrapError(null);
        if (epochs.tabsEpochRef.current === startTabsEpoch) {
          const nextTabs = reconcileTabsPreservingRefs(refs.tabsRef.current, snapshot.tabs);
          refs.tabsRef.current = nextTabs;
          refs.activeTabIdRef.current = snapshot.activeTabId;
          setters.setTabs(nextTabs);
          setters.setActiveTabId(snapshot.activeTabId);
          setters.setTranslateStates((prev) => pruneTranslateStates(prev, nextTabs));
        }
        if (epochs.groupsEpochRef.current === startGroupsEpoch) {
          setters.setTabGroups(snapshot.tabGroups);
        }
        if (snapshot.tabFolders && epochs.foldersEpochRef.current === startFoldersEpoch) {
          setters.setTabFolders(snapshot.tabFolders);
        }
        if (epochs.workspacesListEpochRef.current === startWorkspacesListEpoch) {
          refs.workspacesRef.current = snapshot.workspaces;
          setters.setWorkspaces(snapshot.workspaces);
        }
        if (epochs.activeWorkspaceEpochRef.current === startActiveWorkspaceEpoch) {
          refs.activeWorkspaceIdRef.current = snapshot.activeWorkspaceId;
          setters.setActiveWorkspaceId(snapshot.activeWorkspaceId);
        }
        syncWorkspaceAndPrivateTheme(
          refs.tabsRef.current,
          refs.activeTabIdRef.current,
          refs.workspacesRef.current,
          refs.activeWorkspaceIdRef.current
        );
        if (epochs.splitViewEpochRef.current === startSplitEpoch) {
          setters.setSplitView(snapshot.splitView);
        }
        if (epochs.windowStateEpochRef.current === startWindowEpoch) {
          setters.setWindowState(snapshot.windowState);
        }
        setters.setUncleanShutdown(Boolean(snapshot.uncleanShutdown));
        const startBoostsEpoch = settingsDispatch.boostsEpochRef?.current ?? 0;
        if (snapshot.activeSiteSecurity && epochs.secReqSeqRef.current === startSecSeq) {
          const snapActiveTab = snapshot.tabs.find(
            (t) => t.id === snapshot.activeTabId && t.workspaceId === snapshot.activeWorkspaceId
          );
          const secTarget = {
            tabId: snapActiveTab?.id ?? snapshot.activeTabId ?? null,
            url: snapActiveTab?.url ?? snapshot.activeSiteSecurity.url ?? null,
          };
          refs.lastSecTargetRef.current = secTarget;
          refs.hydratedSecTargetRef.current = secTarget;
          setters.setActiveSiteSecurity(snapshot.activeSiteSecurity);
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

        hydrateAuxiliaryBootstrapCollections({
          api,
          boot: snapshot.bootstrap,
          isMounted: () => mounted,
          startBookmarksEpoch,
          getBookmarksEpoch: () => epochs.bookmarksEpochRef.current,
          setBookmarks: setters.setBookmarks,
          startDownloadsEpoch,
          getDownloadsEpoch: () => epochs.downloadsEpochRef.current,
          downloadsBootstrappedRef: refs.downloadsBootstrappedRef,
          notifiedStartedIdsRef: refs.notifiedStartedIdsRef,
          notifiedTerminalIdsRef: refs.notifiedTerminalIdsRef,
          setDownloads: setters.setDownloads,
          startBoostsEpoch,
          getBoostsEpoch: () => settingsDispatch.boostsEpochRef?.current ?? 0,
          setBoosts: settingsDispatch.setBoosts,
        });
      } catch (err) {
        console.warn('[useBrowserStore] Bootstrap failed:', err);
        if (mounted) {
          bootstrapCoordinator?.publishSnapshot(null);
          setters.setBootstrapError(
            err instanceof Error && err.message.trim()
              ? err.message
              : translateCached(langRef.current, 'common.actionFailed')
          );
        }
      } finally {
        if (mounted) setters.setReady(true);
      }
    }

    const unsubs = [
      api.on.tabsUpdated((payload) => {
        const prevTabsById = buildNormalizedTabUrlMap(refs.tabsRef.current);
        epochs.tabsEpochRef.current += 1;
        const nextTabs = reconcileTabsPreservingRefs(refs.tabsRef.current, payload.tabs);
        refs.tabsRef.current = nextTabs;
        refs.activeTabIdRef.current = payload.activeTabId;
        setters.setTabs(nextTabs);
        setters.setActiveTabId(payload.activeTabId);
        if (payload.activeWorkspaceId) {
          epochs.activeWorkspaceEpochRef.current += 1;
          refs.activeWorkspaceIdRef.current = payload.activeWorkspaceId;
          setters.setActiveWorkspaceId(payload.activeWorkspaceId);
        }
        syncWorkspaceAndPrivateTheme(
          nextTabs,
          payload.activeTabId,
          refs.workspacesRef.current,
          refs.activeWorkspaceIdRef.current
        );
        setters.setTranslateStates((prev) => pruneTranslateStates(prev, nextTabs, prevTabsById));
      }),
      api.on.groupsUpdated((groups) => {
        epochs.groupsEpochRef.current += 1;
        setters.setTabGroups(groups);
      }),
      api.on.workspacesUpdated((payload) => {
        epochs.workspacesListEpochRef.current += 1;
        epochs.activeWorkspaceEpochRef.current += 1;
        refs.workspacesRef.current = payload.workspaces;
        refs.activeWorkspaceIdRef.current = payload.activeWorkspaceId;
        setters.setWorkspaces(payload.workspaces);
        setters.setActiveWorkspaceId(payload.activeWorkspaceId);
        const currentTabs = refs.tabsRef.current;
        const nextActiveId = resolveActiveTabForWorkspace(
          currentTabs,
          refs.activeTabIdRef.current,
          payload.activeWorkspaceId
        );
        refs.activeTabIdRef.current = nextActiveId;
        setters.setActiveTabId(nextActiveId);
        syncWorkspaceAndPrivateTheme(
          currentTabs,
          nextActiveId,
          payload.workspaces,
          payload.activeWorkspaceId
        );
      }),
      api.on.splitViewUpdated((state) => {
        epochs.splitViewEpochRef.current += 1;
        setters.setSplitView(state);
      }),
      api.on.windowStateUpdated((state) => {
        epochs.windowStateEpochRef.current += 1;
        setters.setWindowState(state);
      }),
      api.on.downloadsUpdated((d) => {
        epochs.downloadsEpochRef.current += 1;
        if (!refs.downloadsBootstrappedRef.current) {
          seedDownloadNotificationSets(
            d,
            refs.notifiedStartedIdsRef.current,
            refs.notifiedTerminalIdsRef.current
          );
          refs.downloadsBootstrappedRef.current = true;
          setters.setDownloads(d);
          return;
        }
        const batch = collectDownloadNotifications(
          d,
          refs.notifiedStartedIdsRef.current,
          refs.notifiedTerminalIdsRef.current
        );
        if (batch.clearUnread) {
          setters.setHasUnreadDownload(false);
        }
        if (batch.markUnread) {
          setters.setHasUnreadDownload(true);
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
        setters.setDownloads(d);
      }),
      api.on.findInPageResult((r) => setters.setFindResult(r)),
      api.on.translateState((payload) => {
        if (!payload?.tabId) return;
        setters.setTranslateStates((prev) =>
          applyTranslateStateUpdate(prev, payload, refs.tabsRef.current)
        );
      }),
      ...(api.on.foldersUpdated
        ? [
            api.on.foldersUpdated((folders) => {
              epochs.foldersEpochRef.current += 1;
              setters.setTabFolders(folders);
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
    epochs,
    refs,
    setters,
  ]);
}
