import React from 'react';
import {
  ActiveTabContext,
  TabsActionsContext,
  TabsCoreContext,
  TabsListContext,
} from '../../src/renderer/src/store/contexts';
import { TabSelectorStoreContext } from '../../src/renderer/src/store/tabSelectorStore';
import type {
  ActiveTabContextValue,
  TabsActionsContextValue,
  TabsCoreContextValue,
  TabsListContextValue,
} from '../../src/renderer/src/store/types';

export const TabsCoreTestProvider: React.FC<{
  value: TabsCoreContextValue;
  children?: React.ReactNode;
}> = ({ value, children }) => {
  const tabsListValue: TabsListContextValue = {
    ready: value.ready,
    tabs: value.tabs,
    workspaceTabs: value.workspaceTabs,
    visibleTabs: value.visibleTabs ?? value.workspaceTabs,
    essentialsTabs: value.essentialsTabs ?? [],
    workspacePinnedTabs: value.workspacePinnedTabs ?? [],
    todayTabs: value.todayTabs ?? [],
    tabFolders: value.tabFolders ?? [],
    tabStripScope: value.tabStripScope ?? 'workspace',
    lockedWorkspaceIds: value.lockedWorkspaceIds ?? [],
    tabGroups: value.tabGroups,
    workspaces: value.workspaces,
    activeWorkspaceId: value.activeWorkspaceId,
    activeWorkspace: value.activeWorkspace,
    splitView: value.splitView,
    uncleanShutdown: value.uncleanShutdown,
    bootstrapError: value.bootstrapError ?? null,
  };
  const activeTabValue: ActiveTabContextValue = {
    activeTabId: value.activeTabId,
    activeTab: value.activeTab,
  };
  const tabsActionsValue: TabsActionsContextValue = {
    retryBootstrap: value.retryBootstrap ?? (() => {}),
    dismissCrashBanner: value.dismissCrashBanner,
    openInternalPage: value.openInternalPage,
    toggleReaderMode: value.toggleReaderMode,
    closeTabsToRight: value.closeTabsToRight,
  };

  return (
    <TabSelectorStoreContext.Provider value={false}>
      <TabsActionsContext.Provider value={tabsActionsValue}>
        <TabsListContext.Provider value={tabsListValue}>
          <ActiveTabContext.Provider value={activeTabValue}>
            <TabsCoreContext.Provider value={value}>{children}</TabsCoreContext.Provider>
          </ActiveTabContext.Provider>
        </TabsListContext.Provider>
      </TabsActionsContext.Provider>
    </TabSelectorStoreContext.Provider>
  );
};
