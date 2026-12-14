import { useMemo, useSyncExternalStore } from 'react';
import type { Tab } from '@shared/types';
import { isInternalUrl } from '../utils/format';

const UNGROUPED_ISLANDS_STORAGE_KEY = 'aether.ungroupedIslands';
const ISLAND_PALETTE = ['#6366f1', '#10b981', '#06b6d4', '#f59e0b', '#ec4899', '#8b5cf6'];

export interface TabIslandState {
  ungroupedDomains: string[];
  collapsedDomains: Record<string, boolean>;
}

function isEphemeralIslandId(domain: string): boolean {
  return domain.startsWith('isl-');
}

function loadUngroupedDomains(): string[] {
  try {
    if (typeof localStorage === 'undefined') return [];
    const raw = localStorage.getItem(UNGROUPED_ISLANDS_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed)
      ? parsed.filter(
          (item): item is string =>
            typeof item === 'string' && item.length > 0 && !isEphemeralIslandId(item)
        )
      : [];
  } catch {
    return [];
  }
}

function saveUngroupedDomains(domains: string[]): void {
  try {
    if (typeof localStorage === 'undefined') return;
    const persistent = domains.filter((d) => !isEphemeralIslandId(d));
    localStorage.setItem(UNGROUPED_ISLANDS_STORAGE_KEY, JSON.stringify(persistent));
  } catch {
    // ignore storage errors
  }
}

let state: TabIslandState = {
  ungroupedDomains: loadUngroupedDomains(),
  collapsedDomains: {},
};

const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of listeners) {
    listener();
  }
}

export function subscribeTabIslands(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getTabIslandsSnapshot(): TabIslandState {
  return state;
}

export function ungroupIslandDomain(domain: string): void {
  if (!domain || state.ungroupedDomains.includes(domain)) return;
  const nextDomains = [...state.ungroupedDomains, domain];
  const nextCollapsed = { ...state.collapsedDomains };
  delete nextCollapsed[domain];
  state = {
    ungroupedDomains: nextDomains,
    collapsedDomains: nextCollapsed,
  };
  saveUngroupedDomains(nextDomains);
  emit();
}

export function regroupAllIslands(): void {
  if (state.ungroupedDomains.length === 0) return;
  state = {
    ...state,
    ungroupedDomains: [],
  };
  saveUngroupedDomains([]);
  emit();
}

export function toggleIslandCollapsed(domain: string): void {
  if (!domain) return;
  const nextCollapsed = { ...state.collapsedDomains };
  if (nextCollapsed[domain]) {
    delete nextCollapsed[domain];
  } else {
    nextCollapsed[domain] = true;
  }
  state = {
    ...state,
    collapsedDomains: nextCollapsed,
  };
  emit();
}

export function pruneClosedIslandDomains(tabs: readonly Pick<Tab, 'url' | 'islandId'>[]): void {
  const collapsedKeys = Object.keys(state.collapsedDomains);
  if (collapsedKeys.length === 0) return;
  const emptySet = new Set<string>();
  const activeKeys = new Set<string>();
  for (const tab of tabs) {
    const key = getTabIslandKey(tab, true, emptySet);
    if (key) activeKeys.add(key);
  }
  let changed = false;
  const nextCollapsed: Record<string, boolean> = {};
  for (const key of collapsedKeys) {
    if (state.collapsedDomains[key] && activeKeys.has(key)) {
      nextCollapsed[key] = true;
    } else {
      changed = true;
    }
  }
  if (changed) {
    state = {
      ...state,
      collapsedDomains: nextCollapsed,
    };
    emit();
  }
}

export function useTabIslands() {
  const snapshot = useSyncExternalStore(
    subscribeTabIslands,
    getTabIslandsSnapshot,
    getTabIslandsSnapshot
  );
  return useMemo(
    () => ({
      ungroupedDomains: snapshot.ungroupedDomains,
      collapsedDomains: snapshot.collapsedDomains,
      ungroupIslandDomain,
      regroupAllIslands,
      toggleIslandCollapsed,
    }),
    [snapshot]
  );
}

export function getIslandColor(key: string): string {
  let h = 0;
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) | 0;
  return ISLAND_PALETTE[Math.abs(h) % ISLAND_PALETTE.length] ?? '#6366f1';
}

export function getTabIslandKey(
  tab: Pick<Tab, 'url' | 'islandId'>,
  autoTabIslands: boolean,
  ungroupedSet: ReadonlySet<string>
): string {
  if (!autoTabIslands || isInternalUrl(tab.url)) return '';
  let key = tab.islandId?.trim() ?? '';
  if (!key) {
    try {
      const parsed = new URL(tab.url);
      if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
        key = parsed.hostname.replace(/^www\./i, '');
      }
    } catch {
      key = '';
    }
  }
  if (!key || ungroupedSet.has(key)) return '';
  return key;
}

export type UngroupedTabSegment =
  | { type: 'single'; tab: Tab }
  | { type: 'island'; key: string; colorHex: string; tabs: Tab[]; startIndex: number };

export function segmentUnpinnedIntoIslands(
  tabs: Tab[],
  autoTabIslands: boolean,
  ungroupedDomains: readonly string[]
): UngroupedTabSegment[] {
  const ungroupedSet = new Set(ungroupedDomains);
  const segments: UngroupedTabSegment[] = [];
  let i = 0;

  while (i < tabs.length) {
    const tab = tabs[i];
    if (!tab) break;
    const islandKey = getTabIslandKey(tab, autoTabIslands, ungroupedSet);
    if (islandKey) {
      let j = i + 1;
      while (j < tabs.length) {
        const nextTab = tabs[j];
        if (!nextTab) break;
        const nextKey = getTabIslandKey(nextTab, autoTabIslands, ungroupedSet);
        if (nextKey !== islandKey) break;
        j++;
      }
      if (j - i >= 2) {
        segments.push({
          type: 'island',
          key: islandKey,
          colorHex: getIslandColor(islandKey),
          tabs: tabs.slice(i, j),
          startIndex: i,
        });
        i = j;
        continue;
      }
    }
    segments.push({ type: 'single', tab });
    i++;
  }

  return segments;
}
