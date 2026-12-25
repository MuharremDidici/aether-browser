import type { Dispatch, SetStateAction } from 'react';
import type { SiteSecurityInfo } from '@shared/security-types';
import type { Tab, TranslateStatePayload } from '@shared/types';
import { normalizeTranslateUrlForMatch } from '../../utils/translate';
import { logIgnoredError } from '../../utils/logIgnoredError';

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
  setSiteSecurity: Dispatch<SetStateAction<SiteSecurityInfo | null>>;
}): Promise<void> {
  const {
    tabId,
    url,
    lastTargetRef,
    nextSeq,
    getCurrentSeq,
    isMounted,
    getSiteInfo,
    setSiteSecurity,
  } = params;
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
  } catch (err) {
    logIgnoredError('TabsProvider.refreshSiteSecurity', err);
    if (isMounted() && getCurrentSeq() === seq) {
      if (targetChanged) {
        setSiteSecurity(null);
      } else {
        setSiteSecurity((prevSec) => (prevSec && prevSec.url === url ? prevSec : null));
      }
    }
  }
}

export const SINGLETON_INTERNAL_HOSTS = new Set([
  'settings',
  'bookmarks',
  'history',
  'downloads',
  'extensions',
  'performance',
  'vault',
  'work',
  'profiles',
]);

export function getInternalPageHost(url: string): string | null {
  const trimmed = url.trim();
  if (!/^aether:\/\//i.test(trimmed)) return null;
  const host = (trimmed.replace(/^aether:\/\//i, '').split(/[/?#]/)[0] ?? '').toLowerCase();
  return host || null;
}

export function buildNormalizedTabUrlMap(tabs: Tab[]): Map<string, string> {
  return new Map(tabs.map((t) => [t.id, normalizeTranslateUrlForMatch(t.url)]));
}

export function pruneTranslateStates(
  prev: Record<string, TranslateStatePayload>,
  nextTabs: Tab[],
  prevTabsById?: Map<string, string>
): Record<string, TranslateStatePayload> {
  const keys = Object.keys(prev);
  if (keys.length === 0) return prev;
  const openUrls = buildNormalizedTabUrlMap(nextTabs);
  let changed = false;
  const next: Record<string, TranslateStatePayload> = {};
  for (const k of keys) {
    const entry = prev[k];
    const nextUrl = openUrls.get(k);
    if (!entry || nextUrl === undefined) {
      changed = true;
      continue;
    }
    const prevUrl = prevTabsById?.get(k);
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
}

export function applyTranslateStateUpdate(
  prev: Record<string, TranslateStatePayload>,
  payload: TranslateStatePayload,
  tabs: Tab[]
): Record<string, TranslateStatePayload> {
  const existing = prev[payload.tabId];
  if (
    existing &&
    typeof existing.revision === 'number' &&
    typeof payload.revision === 'number' &&
    payload.revision < existing.revision
  ) {
    return prev;
  }
  const tab = tabs.find((t) => t.id === payload.tabId);
  if (
    tab &&
    payload.url &&
    normalizeTranslateUrlForMatch(payload.url) !== normalizeTranslateUrlForMatch(tab.url)
  ) {
    return prev;
  }
  return { ...prev, [payload.tabId]: payload };
}

export function resolveActiveTabForWorkspace(
  tabs: Tab[],
  prevActiveId: string | null,
  workspaceId: string
): string | null {
  const prevStillInWs =
    prevActiveId && tabs.some((t) => t.id === prevActiveId && t.workspaceId === workspaceId);
  return prevStillInWs
    ? prevActiveId
    : (tabs.find((t) => t.workspaceId === workspaceId)?.id ?? null);
}
