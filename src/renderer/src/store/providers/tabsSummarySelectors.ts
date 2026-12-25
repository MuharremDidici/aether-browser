import type { Tab, Workspace } from '@shared/types';
import { getHostname, isInternalUrl } from '../../utils/format';

export interface WorkspaceSummary {
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  workspaces: Workspace[];
  lockedWorkspaceIds: string[];
  tabStripScope: 'workspace' | 'unified';
}

export interface ActiveTabSummary {
  id: string;
  url: string;
  title: string;
  favicon: string;
  workspaceId: string;
  isPrivate: boolean;
  isLoading: boolean;
  isInternal: boolean;
}

export type HostFaviconMap = Record<string, string>;

export function areStringArraysEqual(a: readonly string[], b: readonly string[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

export function isWorkspaceSummaryEqual(a: WorkspaceSummary, b: WorkspaceSummary): boolean {
  return (
    a.activeWorkspaceId === b.activeWorkspaceId &&
    a.activeWorkspace === b.activeWorkspace &&
    a.workspaces === b.workspaces &&
    a.tabStripScope === b.tabStripScope &&
    areStringArraysEqual(a.lockedWorkspaceIds, b.lockedWorkspaceIds)
  );
}

export function buildActiveTabSummary(tab: Tab | null): ActiveTabSummary | null {
  if (!tab) return null;
  return {
    id: tab.id,
    url: tab.url,
    title: tab.title,
    favicon: tab.favicon,
    workspaceId: tab.workspaceId,
    isPrivate: Boolean(tab.isPrivate),
    isLoading: Boolean(tab.isLoading),
    isInternal: isInternalUrl(tab.url),
  };
}

export function isActiveTabSummaryEqual(
  a: ActiveTabSummary | null,
  b: ActiveTabSummary | null
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.id === b.id &&
    a.url === b.url &&
    a.title === b.title &&
    a.favicon === b.favicon &&
    a.workspaceId === b.workspaceId &&
    a.isPrivate === b.isPrivate &&
    a.isLoading === b.isLoading &&
    a.isInternal === b.isInternal
  );
}

export function buildHostFaviconMap(tabs: readonly Tab[]): HostFaviconMap {
  const next: HostFaviconMap = {};
  for (const tab of tabs) {
    if (!tab.favicon || !tab.url || isInternalUrl(tab.url)) continue;
    const host = getHostname(tab.url).toLowerCase();
    if (host && !next[host]) {
      next[host] = tab.favicon;
    }
  }
  return next;
}

export function areHostFaviconMapsEqual(a: HostFaviconMap, b: HostFaviconMap): boolean {
  if (a === b) return true;
  const aKeys = Object.keys(a);
  const bKeys = Object.keys(b);
  if (aKeys.length !== bKeys.length) return false;
  for (const key of aKeys) {
    if (a[key] !== b[key]) return false;
  }
  return true;
}
