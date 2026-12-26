import React, { useCallback, useMemo, useRef } from 'react';
import { getAetherAPI } from '../services/aetherClient';
import {
  BootstrapCoordinatorContext,
  createBootstrapCoordinator,
} from './bootstrapCoordinator';
import { ApiContext } from './contexts';
import type { ToastTone } from './types';
import {
  AppUpdateProvider,
  ExtensionsProvider,
  OmniboxOverlayProvider,
  OverlayProvider,
  PermissionPromptProvider,
  ProfilesProvider,
  SidebarAppProvider,
  TunnelProvider,
  VaultAutofillProvider,
} from './auxiliaryProviders';
import { SettingsProvider, normalizeShellSettings } from './providers/SettingsProvider';
import { TabMetricsProvider } from './providers/TabMetricsProvider';
import { TabsProvider, executeSiteSecurityRefresh } from './providers/TabsProvider';
import { TelemetryProvider } from './providers/TelemetryProvider';
import {
  mergeTabMetricDeltas,
  reconcileTabsPreservingRefs,
} from './tabSharing';

export * from './types';
export * from './contexts';
export * from './CapabilityGate';
export {
  shallowEqual,
  useActiveTabIdSelector,
  useActiveTabMetaSelector,
  useHibernatedCountSelector,
  useOverlaySelector,
  useSplitViewSelector,
  useTabCountSelector,
  useTabSelector,
  useWorkspaceTabCountSelector,
  useWorkspacesSelector,
  type ActiveTabMeta,
  type OverlaySelectorState,
  type TabSelectorState,
} from './tabSelectorStore';
export {
  applyTabPatchPreservingRefs,
  type TabPatchFields,
  type TabPatchPayload,
} from './providers/useTabsSubscriptions';
export {
  buildTabFolderTree,
  filterUnifiedTabStrip,
  getDescendantFolderIds,
  getEssentialsTabs,
  getTabsInFolder,
  getTodayTabs,
  getVisibleTabStripTabs,
  getWorkspacePinnedTabs,
  type TabFolderTreeNode,
} from './tabIslands';
export {
  executeSiteSecurityRefresh,
  mergeTabMetricDeltas,
  normalizeShellSettings,
  reconcileTabsPreservingRefs,
};

export const BrowserProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const api = useMemo(() => getAetherAPI(), []);
  const bootstrapCoordinator = useMemo(() => createBootstrapCoordinator(), [api]);
  const toastRef = useRef<(msg: string, tone?: ToastTone) => void>(() => {});
  const handleProviderError = useCallback((msg: string) => {
    toastRef.current(msg, 'error');
  }, []);

  return (
    <ApiContext.Provider value={api}>
      <BootstrapCoordinatorContext.Provider value={bootstrapCoordinator}>
        <SettingsProvider onError={handleProviderError}>
          <TelemetryProvider toastRef={toastRef}>
            <OmniboxOverlayProvider>
              <OverlayProvider>
                <PermissionPromptProvider>
                  <AppUpdateProvider>
                    <TunnelProvider>
                      <ExtensionsProvider>
                        <ProfilesProvider>
                          <SidebarAppProvider>
                            <VaultAutofillProvider>
                              <TabMetricsProvider>
                                <TabsProvider>{children}</TabsProvider>
                              </TabMetricsProvider>
                            </VaultAutofillProvider>
                          </SidebarAppProvider>
                        </ProfilesProvider>
                      </ExtensionsProvider>
                    </TunnelProvider>
                  </AppUpdateProvider>
                </PermissionPromptProvider>
              </OverlayProvider>
            </OmniboxOverlayProvider>
          </TelemetryProvider>
        </SettingsProvider>
      </BootstrapCoordinatorContext.Provider>
    </ApiContext.Provider>
  );
};
