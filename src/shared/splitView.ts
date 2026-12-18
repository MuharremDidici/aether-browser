import type { SplitViewState, Tab } from './types';

/**
 * Returns true only when split view is enabled with two distinct pane tabs
 * and the currently active tab belongs to that paired session.
 */
export function isSplitViewShowing(
  splitView: Pick<SplitViewState, 'enabled' | 'leftTabId' | 'rightTabId'>,
  activeTabId: string | null | undefined
): boolean {
  return Boolean(
    splitView.enabled &&
      activeTabId &&
      splitView.leftTabId &&
      splitView.rightTabId &&
      splitView.leftTabId !== splitView.rightTabId &&
      (activeTabId === splitView.leftTabId || activeTabId === splitView.rightTabId)
  );
}

/**
 * Returns all open tabs eligible to be placed into either split pane,
 * matching the anchor pane tab's workspace and privacy parity in tab order.
 */
export function getEligibleSplitPaneTabs(
  tabs: Tab[],
  splitView: SplitViewState,
  activeWorkspaceId: string
): Tab[] {
  const anchorTab =
    (splitView.leftTabId ? tabs.find((tab) => tab.id === splitView.leftTabId) : undefined) ??
    (splitView.rightTabId ? tabs.find((tab) => tab.id === splitView.rightTabId) : undefined) ??
    null;
  const anchorWorkspaceId = anchorTab?.workspaceId ?? activeWorkspaceId;
  const anchorIsPrivate = Boolean(anchorTab?.isPrivate);

  return tabs.filter(
    (tab) =>
      tab.workspaceId === anchorWorkspaceId &&
      Boolean(tab.isPrivate) === anchorIsPrivate
  );
}
