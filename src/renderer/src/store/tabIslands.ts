import { useMemo, useSyncExternalStore } from 'react';
import type { Tab, TabFolder, Workspace } from '@shared/types';
import { isInternalUrl } from '../utils/format';
import { logIgnoredError } from '../utils/logIgnoredError';

const UNGROUPED_ISLANDS_STORAGE_KEY = 'aether.ungroupedIslands';
const ISLAND_PALETTE = [
  'var(--aether-group-blue, #3b82f6)',
  'var(--aether-group-emerald, #10b981)',
  'var(--aether-group-cyan, #06b6d4)',
  'var(--aether-group-amber, #f59e0b)',
  'var(--aether-group-rose, #f43f5e)',
  'var(--aether-group-purple, #8b5cf6)',
  'var(--aether-group-orange, #f97316)',
  'var(--aether-group-slate, #64748b)',
] as const;

const ISLAND_BRAND_LABELS: Readonly<Record<string, string>> = {
  'x.com': 'X',
  'twitter.com': 'X',
  'github.com': 'GitHub',
  'youtube.com': 'YouTube',
  'youtu.be': 'YouTube',
  'reddit.com': 'Reddit',
  'linkedin.com': 'LinkedIn',
  'stackoverflow.com': 'Stack Overflow',
  'npmjs.com': 'npm',
  'twitch.tv': 'Twitch',
  'chatgpt.com': 'ChatGPT',
  'openai.com': 'OpenAI',
  'wikipedia.org': 'Wikipedia',
  'docs.google.com': 'Google Docs',
  'mail.google.com': 'Gmail',
  'drive.google.com': 'Google Drive',
  'google.com': 'Google',
  'discord.com': 'Discord',
  'spotify.com': 'Spotify',
  'figma.com': 'Figma',
  'notion.so': 'Notion',
  'linear.app': 'Linear',
  'developer.mozilla.org': 'MDN',
  'rust-lang.org': 'Rust',
  'crates.io': 'crates.io',
  'netflix.com': 'Netflix',
  'instagram.com': 'Instagram',
  'facebook.com': 'Facebook',
  'whatsapp.com': 'WhatsApp',
  'telegram.org': 'Telegram',
  'news.ycombinator.com': 'Hacker News',
};

const MULTI_PART_TLDS = new Set([
  'co.uk',
  'org.uk',
  'ac.uk',
  'gov.uk',
  'com.tr',
  'org.tr',
  'gov.tr',
  'edu.tr',
  'net.tr',
  'com.br',
  'com.au',
  'co.jp',
  'co.kr',
  'co.in',
  'co.nz',
  'com.mx',
  'com.sg',
  'com.hk',
]);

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
  } catch (err) {
    logIgnoredError('tabIslands.loadUngrouped', err);
    return [];
  }
}

function saveUngroupedDomains(domains: string[]): void {
  try {
    if (typeof localStorage === 'undefined') return;
    const persistent = domains.filter((d) => !isEphemeralIslandId(d));
    localStorage.setItem(UNGROUPED_ISLANDS_STORAGE_KEY, JSON.stringify(persistent));
  } catch (err) {
    logIgnoredError('tabIslands.saveUngrouped', err);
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

function subscribeTabIslands(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getTabIslandsSnapshot(): TabIslandState {
  return state;
}

export function resetTabIslandsForTests(): void {
  state = {
    ungroupedDomains: [],
    collapsedDomains: {},
  };
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.removeItem(UNGROUPED_ISLANDS_STORAGE_KEY);
    }
  } catch (err) {
    logIgnoredError('tabIslands.resetForTests', err);
  }
  emit();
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

function regroupAllIslands(): void {
  if (state.ungroupedDomains.length === 0) return;
  state = {
    ...state,
    ungroupedDomains: [],
  };
  saveUngroupedDomains([]);
  emit();
}

function toggleIslandCollapsed(domain: string): void {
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
  return ISLAND_PALETTE[Math.abs(h) % ISLAND_PALETTE.length] ?? ISLAND_PALETTE[0];
}

function stripCommonSubdomain(hostname: string): string {
  return hostname.trim().toLowerCase().replace(/^(?:www|m|mobile|web)\./, '');
}

function getRegistrableHost(cleanHost: string): string {
  if (!cleanHost) return '';
  if (cleanHost === 'localhost' || /^\d+(?:\.\d+){3}$/.test(cleanHost) || cleanHost.includes(':')) {
    return cleanHost;
  }
  const parts = cleanHost.split('.').filter(Boolean);
  if (parts.length <= 2) return cleanHost;
  const tail2 = `${parts[parts.length - 2]}.${parts[parts.length - 1]}`;
  if (MULTI_PART_TLDS.has(tail2) && parts.length >= 3) {
    return `${parts[parts.length - 3]}.${tail2}`;
  }
  return tail2;
}

function asciiTitleToken(token: string): string {
  if (!token) return '';
  const first = token.charAt(0);
  const upperFirst = first >= 'a' && first <= 'z' ? first.toUpperCase() : first;
  return `${upperFirst}${token.slice(1)}`;
}

function formatHostnameDisplayLabel(rawHost: string): string {
  const cleanHost = stripCommonSubdomain(rawHost);
  if (!cleanHost || isEphemeralIslandId(cleanHost)) return '';
  const directBrand = ISLAND_BRAND_LABELS[cleanHost];
  if (directBrand) return directBrand;
  const registrable = getRegistrableHost(cleanHost);
  const registrableBrand = ISLAND_BRAND_LABELS[registrable];
  if (registrableBrand) return registrableBrand;
  if (registrable === 'localhost') return 'Localhost';
  if (/^\d+(?:\.\d+){3}$/.test(registrable)) return registrable;
  const primary = registrable.split('.')[0] ?? cleanHost;
  if (!primary || isEphemeralIslandId(primary)) return '';
  return primary
    .split(/[-_]+/)
    .filter(Boolean)
    .map(asciiTitleToken)
    .join(' ');
}

function extractTabHostname(url: string): string {
  if (!url || isInternalUrl(url)) return '';
  try {
    const parsed = new URL(url);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return stripCommonSubdomain(parsed.hostname);
    }
  } catch (err) {
    logIgnoredError('tabIslands.extractHostname', err);
  }
  return '';
}

/**
 * Derives a human-readable display label for an Auto Tab Island from its tabs'
 * dominant registrable hostname (with root-tab title fallback).
 * NEVER returns a raw internal `isl-*` identifier.
 */
export function deriveIslandDisplayLabel(
  islandKey: string,
  tabs: readonly Pick<Tab, 'url' | 'title'>[]
): string {
  const hostCounts = new Map<string, { count: number; rawHost: string }>();
  for (const tab of tabs) {
    const cleanHost = extractTabHostname(tab.url);
    if (!cleanHost) continue;
    const groupKey = ISLAND_BRAND_LABELS[cleanHost] ? cleanHost : getRegistrableHost(cleanHost);
    const existing = hostCounts.get(groupKey);
    if (existing) {
      existing.count += 1;
    } else {
      hostCounts.set(groupKey, { count: 1, rawHost: cleanHost });
    }
  }

  let bestHost = '';
  let bestCount = 0;
  for (const entry of hostCounts.values()) {
    if (entry.count > bestCount) {
      bestCount = entry.count;
      bestHost = entry.rawHost;
    }
  }

  if (bestHost) {
    const label = formatHostnameDisplayLabel(bestHost);
    if (label) return label;
  }

  if (islandKey && !isEphemeralIslandId(islandKey)) {
    const fromKey = formatHostnameDisplayLabel(islandKey);
    if (fromKey) return fromKey;
  }

  for (const tab of tabs) {
    const cleanedTitle = (tab.title ?? '')
      .replace(/^\(\d+\+?\)\s*/, '')
      .trim();
    if (cleanedTitle && !isEphemeralIslandId(cleanedTitle.toLowerCase())) {
      return cleanedTitle.length > 24 ? `${cleanedTitle.slice(0, 23).trimEnd()}…` : cleanedTitle;
    }
  }

  return 'Tab Group';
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
    } catch (err) {
      logIgnoredError('tabIslands.parseUrl', err);
      key = '';
    }
  }
  if (!key || ungroupedSet.has(key)) return '';
  return key;
}

export interface TabIslandSegment {
  type: 'island';
  key: string;
  displayLabel: string;
  colorHex: string;
  tabs: Tab[];
  startIndex: number;
}

export type UngroupedTabSegment =
  | { type: 'single'; tab: Tab }
  | TabIslandSegment;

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
        const islandTabs = tabs.slice(i, j);
        segments.push({
          type: 'island',
          key: islandKey,
          displayLabel: deriveIslandDisplayLabel(islandKey, islandTabs),
          colorHex: getIslandColor(islandKey),
          tabs: islandTabs,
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

export interface TabFolderTreeNode {
  folder: TabFolder;
  depth: number;
  visualDepth: number;
  children: TabFolderTreeNode[];
}

const MAX_FOLDER_DEPTH = 32;
const MAX_VISUAL_FOLDER_DEPTH = 4;

/**
 * Builds a deterministic, cycle-safe nested tree of `TabFolder`s for a workspace.
 * `visualDepth` is capped at 4 so deep nesting stays legible in narrow rails.
 */
export function buildTabFolderTree(
  folders: readonly TabFolder[],
  workspaceId: string
): TabFolderTreeNode[] {
  const wsFolders = folders
    .filter((f) => f.workspaceId === workspaceId)
    .slice()
    .sort((a, b) => a.order - b.order || a.name.localeCompare(b.name));

  const byId = new Map(wsFolders.map((f) => [f.id, f]));
  const childrenByParent = new Map<string | null, TabFolder[]>();
  for (const folder of wsFolders) {
    const validParent =
      folder.parentFolderId &&
      folder.parentFolderId !== folder.id &&
      byId.has(folder.parentFolderId)
        ? folder.parentFolderId
        : null;
    const list = childrenByParent.get(validParent) ?? [];
    list.push(folder);
    childrenByParent.set(validParent, list);
  }

  const visited = new Set<string>();
  const buildNodes = (parentId: string | null, depth: number): TabFolderTreeNode[] => {
    if (depth >= MAX_FOLDER_DEPTH) return [];
    const list = childrenByParent.get(parentId) ?? [];
    const nodes: TabFolderTreeNode[] = [];
    for (const folder of list) {
      if (visited.has(folder.id)) continue;
      visited.add(folder.id);
      nodes.push({
        folder,
        depth,
        visualDepth: Math.min(depth, MAX_VISUAL_FOLDER_DEPTH),
        children: buildNodes(folder.id, depth + 1),
      });
    }
    return nodes;
  };

  return buildNodes(null, 0);
}

/**
 * Returns all descendant folder IDs under `rootFolderId` (cycle-safe).
 */
export function getDescendantFolderIds(
  folders: readonly TabFolder[],
  rootFolderId: string
): string[] {
  const childrenMap = new Map<string, string[]>();
  for (const f of folders) {
    if (!f.parentFolderId || f.parentFolderId === f.id) continue;
    const list = childrenMap.get(f.parentFolderId) ?? [];
    list.push(f.id);
    childrenMap.set(f.parentFolderId, list);
  }
  const result: string[] = [];
  const visited = new Set<string>([rootFolderId]);
  const queue = [...(childrenMap.get(rootFolderId) ?? [])];
  while (queue.length > 0) {
    const id = queue.shift()!;
    if (visited.has(id)) continue;
    visited.add(id);
    result.push(id);
    const kids = childrenMap.get(id);
    if (kids) queue.push(...kids);
  }
  return result;
}

export function getTabsInFolder(tabs: readonly Tab[], folderId: string): Tab[] {
  return tabs.filter((t) => t.folderId === folderId);
}

function isWorkspaceExcludedFromUnified(
  ws: Workspace | undefined,
  lockedWorkspaceIds?: ReadonlySet<string>
): boolean {
  if (!ws) return false;
  return Boolean(
    ws.isPrivate ||
      ws.strictIsolation ||
      ws.lockedByBiometric ||
      lockedWorkspaceIds?.has(ws.id)
  );
}

/**
 * Filters tabs for `tabStripScope === 'unified'`, strictly excluding any tab from
 * `isPrivate`, `strictIsolation`, or `lockedByBiometric` workspaces (and `tab.isPrivate`).
 */
export function filterUnifiedTabStrip(
  tabs: readonly Tab[],
  workspaces: readonly Workspace[],
  lockedWorkspaceIds?: ReadonlySet<string>
): Tab[] {
  const wsById = new Map(workspaces.map((w) => [w.id, w]));
  return tabs.filter((tab) => {
    if (tab.isPrivate) return false;
    const ws = wsById.get(tab.workspaceId);
    return !isWorkspaceExcludedFromUnified(ws, lockedWorkspaceIds);
  });
}

/**
 * Resolves visible tab-strip tabs according to `scope` (`'workspace'` or `'unified'`).
 * When the active workspace itself is private, strict-isolated, or locked, only that
 * workspace's tabs are returned (never merged with other workspaces).
 */
export function getVisibleTabStripTabs(
  tabs: readonly Tab[],
  workspaces: readonly Workspace[],
  activeWorkspaceId: string,
  scope: 'workspace' | 'unified' = 'workspace',
  lockedWorkspaceIds?: ReadonlySet<string>
): Tab[] {
  const activeWs = workspaces.find((w) => w.id === activeWorkspaceId);
  if (scope !== 'unified' || isWorkspaceExcludedFromUnified(activeWs, lockedWorkspaceIds)) {
    return tabs.filter((t) => t.workspaceId === activeWorkspaceId);
  }
  return filterUnifiedTabStrip(tabs, workspaces, lockedWorkspaceIds);
}

/**
 * Cross-workspace Global Essentials tabs (`pinTier === 'essential'`),
 * strictly excluding private, strict-isolated, and locked workspaces.
 */
export function getEssentialsTabs(
  tabs: readonly Tab[],
  workspaces: readonly Workspace[] = [],
  lockedWorkspaceIds?: ReadonlySet<string>
): Tab[] {
  const wsById = new Map(workspaces.map((w) => [w.id, w]));
  return tabs.filter((t) => {
    if (t.pinTier !== 'essential' || t.isPrivate) return false;
    const ws = wsById.get(t.workspaceId);
    return !isWorkspaceExcludedFromUnified(ws, lockedWorkspaceIds);
  });
}

/**
 * Workspace-pinned tabs (`pinTier === 'workspace'` or legacy `isPinned: true` with `pinTier !== 'essential'`).
 */
export function getWorkspacePinnedTabs(
  tabs: readonly Tab[],
  activeWorkspaceId: string
): Tab[] {
  return tabs.filter(
    (t) =>
      t.workspaceId === activeWorkspaceId &&
      (t.pinTier === 'workspace' || (t.isPinned && t.pinTier !== 'essential'))
  );
}

/**
 * Ephemeral "Today" tabs in the active workspace (unpinned, non-essential).
 */
export function getTodayTabs(tabs: readonly Tab[], activeWorkspaceId: string): Tab[] {
  return tabs.filter(
    (t) =>
      t.workspaceId === activeWorkspaceId &&
      !t.isPinned &&
      (!t.pinTier || t.pinTier === 'none')
  );
}
