import type { Tab } from '@shared/types';
import type { TabMetricsMap } from './contexts';

// Compile-time completeness guard: fails `tsc` if a field is added to or removed from `Tab`.
const TAB_SHALLOW_EQUAL_KEYS = [
  'id',
  'url',
  'title',
  'favicon',
  'isLoading',
  'canGoBack',
  'canGoForward',
  'isPinned',
  'isMuted',
  'isAudible',
  'isHibernated',
  'groupId',
  'workspaceId',
  'memoryKB',
  'cpuPercent',
  'lastActiveAt',
  'isPrivate',
  'zoomFactor',
  'scrollY',
  'blockedCount',
  'parentTabId',
  'islandId',
  'isSuspended',
  'mediaPaused',
  'isPip',
  'thumbnailUrl',
  'pinTier',
  'essentialContainerId',
  'folderId',
  'lastTouchedAt',
] as const satisfies readonly (keyof Tab)[];

type MissingTabShallowKey = Exclude<keyof Tab, (typeof TAB_SHALLOW_EQUAL_KEYS)[number]>;
const assertAllTabKeysCovered: MissingTabShallowKey extends never ? true : never = true;
void assertAllTabKeysCovered;

/**
 * Shallow equality check across every `Tab` field so unchanged tabs retain
 * referential identity across `event:tabs-updated` payloads and `React.memo(TabItem)`
 * avoids re-rendering all N tabs on single-tab mutations.
 */
export function areTabsShallowEqual(a: Tab, b: Tab): boolean {
  if (a === b) return true;
  return (
    a.id === b.id &&
    a.url === b.url &&
    a.title === b.title &&
    a.favicon === b.favicon &&
    a.isLoading === b.isLoading &&
    a.canGoBack === b.canGoBack &&
    a.canGoForward === b.canGoForward &&
    a.isPinned === b.isPinned &&
    a.isMuted === b.isMuted &&
    a.isAudible === b.isAudible &&
    a.isHibernated === b.isHibernated &&
    a.groupId === b.groupId &&
    a.workspaceId === b.workspaceId &&
    Object.is(a.memoryKB, b.memoryKB) &&
    Object.is(a.cpuPercent, b.cpuPercent) &&
    Object.is(a.lastActiveAt, b.lastActiveAt) &&
    a.isPrivate === b.isPrivate &&
    Object.is(a.zoomFactor, b.zoomFactor) &&
    Object.is(a.scrollY, b.scrollY) &&
    Object.is(a.blockedCount, b.blockedCount) &&
    a.parentTabId === b.parentTabId &&
    a.islandId === b.islandId &&
    a.isSuspended === b.isSuspended &&
    a.mediaPaused === b.mediaPaused &&
    a.isPip === b.isPip &&
    a.thumbnailUrl === b.thumbnailUrl &&
    a.pinTier === b.pinTier &&
    a.essentialContainerId === b.essentialContainerId &&
    a.folderId === b.folderId &&
    Object.is(a.lastTouchedAt, b.lastTouchedAt)
  );
}

/**
 * Reconciles a newly received `Tab[]` array against the previous `Tab[]` array,
 * reusing exact object references for unchanged tabs (and reusing the previous
 * array reference itself when order and every entry are unchanged).
 */
export function reconcileTabsPreservingRefs(prevTabs: Tab[], nextTabs: Tab[]): Tab[] {
  if (prevTabs.length === 0) {
    return nextTabs;
  }
  if (nextTabs.length === 0) {
    return nextTabs;
  }

  const prevById = new Map<string, Tab>();
  for (const tab of prevTabs) {
    prevById.set(tab.id, tab);
  }

  let identicalToPrev = prevTabs.length === nextTabs.length;
  const reconciled = new Array<Tab>(nextTabs.length);

  for (let i = 0; i < nextTabs.length; i += 1) {
    const incoming = nextTabs[i]!;
    const existing = prevById.get(incoming.id);
    const chosen = existing && areTabsShallowEqual(existing, incoming) ? existing : incoming;
    reconciled[i] = chosen;
    if (identicalToPrev && prevTabs[i] !== chosen) {
      identicalToPrev = false;
    }
  }

  return identicalToPrev ? prevTabs : reconciled;
}

export function mergeTabMetricDeltas(prev: TabMetricsMap, rawDeltas: unknown): TabMetricsMap {
  if (!rawDeltas || typeof rawDeltas !== 'object' || Array.isArray(rawDeltas)) {
    return prev;
  }
  let next: TabMetricsMap | null = null;
  for (const [tabId, rawEntry] of Object.entries(rawDeltas as Record<string, unknown>)) {
    if (!tabId || !rawEntry || typeof rawEntry !== 'object' || Array.isArray(rawEntry)) {
      continue;
    }
    const entryObj = rawEntry as {
      memoryKb?: unknown;
      memoryKB?: unknown;
      cpuPercent?: unknown;
    };
    const prevEntry = prev[tabId];
    const memoryKb =
      typeof entryObj.memoryKb === 'number' && Number.isFinite(entryObj.memoryKb)
        ? entryObj.memoryKb
        : typeof entryObj.memoryKB === 'number' && Number.isFinite(entryObj.memoryKB)
          ? entryObj.memoryKB
          : (prevEntry?.memoryKb ?? 0);
    const cpuPercent =
      typeof entryObj.cpuPercent === 'number' && Number.isFinite(entryObj.cpuPercent)
        ? entryObj.cpuPercent
        : (prevEntry?.cpuPercent ?? 0);
    if (!prevEntry || prevEntry.memoryKb !== memoryKb || prevEntry.cpuPercent !== cpuPercent) {
      if (!next) next = { ...prev };
      next[tabId] = { memoryKb, cpuPercent };
    }
  }
  return next ?? prev;
}
