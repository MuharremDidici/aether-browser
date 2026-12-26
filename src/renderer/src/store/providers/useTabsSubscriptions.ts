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
import { areTabsShallowEqual, reconcileTabsPreservingRefs } from '../tabSharing';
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

export type TabPatchFields = Partial<Omit<Tab, 'id'>>;

export type SingleTabPatchEntry =
  | (Partial<Tab> & { id: string })
  | { tabId: string; patch: TabPatchFields };

export interface TabPatchPayload {
  id?: string;
  tabId?: string;
  tab?: Partial<Tab> & { id: string };
  patch?: TabPatchFields;
  patches?: SingleTabPatchEntry[];
  activeTabId?: string | null;
  activeWorkspaceId?: string;
  /** Allow flat partial `Tab` delta fields alongside `id`/`tabId`. */
  url?: string;
  title?: string;
  favicon?: string;
  isLoading?: boolean;
  canGoBack?: boolean;
  canGoForward?: boolean;
  isPinned?: boolean;
  isMuted?: boolean;
  isAudible?: boolean;
  isHibernated?: boolean;
  groupId?: string | null;
  workspaceId?: string;
  memoryKB?: number;
  cpuPercent?: number;
  lastActiveAt?: number;
  isPrivate?: boolean;
  zoomFactor?: number;
  scrollY?: number;
  blockedCount?: number;
  parentTabId?: string | null;
  islandId?: string | null;
  isSuspended?: boolean;
  mediaPaused?: boolean;
  isPip?: boolean;
  thumbnailUrl?: string;
  pinTier?: Tab['pinTier'];
  essentialContainerId?: string;
  folderId?: string | null;
  lastTouchedAt?: number;
}

type EventsWithOptionalTabPatch = AetherAPI['on'] & {
  tabPatch?: (cb: (payload: TabPatchPayload) => void) => () => void;
};

const PATCH_META_KEYS = new Set([
  'id',
  'tabId',
  'tab',
  'patch',
  'patches',
  'activeTabId',
  'activeWorkspaceId',
]);

function extractFlatTabFields(source: Record<string, unknown>): TabPatchFields {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(source)) {
    if (PATCH_META_KEYS.has(key) || value === undefined) continue;
    out[key] = value;
  }
  return out as TabPatchFields;
}

function collectPatchEntries(
  payload: TabPatchPayload
): Array<{ id: string; fields: TabPatchFields }> {
  const entries: Array<{ id: string; fields: TabPatchFields }> = [];
  if (Array.isArray(payload.patches)) {
    for (const item of payload.patches) {
      if (!item || typeof item !== 'object') continue;
      if ('tabId' in item && typeof item.tabId === 'string' && item.patch) {
        entries.push({ id: item.tabId, fields: item.patch });
      } else if ('id' in item && typeof item.id === 'string') {
        entries.push({
          id: item.id,
          fields: extractFlatTabFields(item as Record<string, unknown>),
        });
      }
    }
    return entries;
  }
  if (payload.tab && typeof payload.tab.id === 'string') {
    entries.push({
      id: payload.tab.id,
      fields: extractFlatTabFields(payload.tab as Record<string, unknown>),
    });
    return entries;
  }
  const targetId =
    typeof payload.id === 'string'
      ? payload.id
      : typeof payload.tabId === 'string'
        ? payload.tabId
        : '';
  if (!targetId) return entries;
  const fields =
    payload.patch && typeof payload.patch === 'object'
      ? payload.patch
      : extractFlatTabFields(payload as Record<string, unknown>);
  entries.push({ id: targetId, fields });
  return entries;
}

/**
 * Applies an incremental `event:tab-patch` delta onto `prevTabs`, preserving exact
 * object references for every untouched tab and returning `prevTabs` unchanged if
 * every patched field already matches.
 */
export function applyTabPatchPreservingRefs(
  prevTabs: Tab[],
  payload: TabPatchPayload | null | undefined
): Tab[] {
  if (!payload || typeof payload !== 'object' || prevTabs.length === 0) {
    return prevTabs;
  }
  const entries = collectPatchEntries(payload);
  if (entries.length === 0) {
    return prevTabs;
  }

  let nextTabs: Tab[] | null = null;
  for (const { id, fields } of entries) {
    const source = nextTabs ?? prevTabs;
    const idx = source.findIndex((t) => t.id === id);
    if (idx === -1) continue;
    const existing = source[idx]!;
    const merged: Tab = { ...existing, ...fields, id: existing.id };
    if (areTabsShallowEqual(existing, merged)) continue;
    if (!nextTabs) nextTabs = prevTabs.slice();
    nextTabs[idx] = merged;
  }
  return nextTabs ?? prevTabs;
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
      ...((api.on as EventsWithOptionalTabPatch).tabPatch
        ? [
            (api.on as EventsWithOptionalTabPatch).tabPatch!((payload) => {
              const prevTabs = refs.tabsRef.current;
              const prevTabsById = buildNormalizedTabUrlMap(prevTabs);
              const nextTabs = applyTabPatchPreservingRefs(prevTabs, payload);
              const hasActiveTabChange =
                payload.activeTabId !== undefined &&
                payload.activeTabId !== refs.activeTabIdRef.current;
              const hasWorkspaceChange = Boolean(
                payload.activeWorkspaceId &&
                  payload.activeWorkspaceId !== refs.activeWorkspaceIdRef.current
              );
              if (nextTabs === prevTabs && !hasActiveTabChange && !hasWorkspaceChange) {
                return;
              }
              epochs.tabsEpochRef.current += 1;
              if (nextTabs !== prevTabs) {
                refs.tabsRef.current = nextTabs;
                setters.setTabs(nextTabs);
              }
              if (hasActiveTabChange) {
                const nextActiveId = payload.activeTabId ?? null;
                refs.activeTabIdRef.current = nextActiveId;
                setters.setActiveTabId(nextActiveId);
              }
              if (hasWorkspaceChange && payload.activeWorkspaceId) {
                epochs.activeWorkspaceEpochRef.current += 1;
                refs.activeWorkspaceIdRef.current = payload.activeWorkspaceId;
                setters.setActiveWorkspaceId(payload.activeWorkspaceId);
              }
              syncWorkspaceAndPrivateTheme(
                nextTabs,
                refs.activeTabIdRef.current,
                refs.workspacesRef.current,
                refs.activeWorkspaceIdRef.current
              );
              if (nextTabs !== prevTabs) {
                setters.setTranslateStates((prev) =>
                  pruneTranslateStates(prev, nextTabs, prevTabsById)
                );
              }
            }),
          ]
        : []),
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
