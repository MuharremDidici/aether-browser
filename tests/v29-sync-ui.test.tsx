// @vitest-environment happy-dom
import React, { useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import type { SyncConfigPatch, SyncStatus } from '@shared/security-types';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { BrowserSettings, Tab } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  AppUpdateContext,
  DEFAULT_APP_UPDATE_STATE,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
  ToastListContext,
} from '../src/renderer/src/store/contexts';
import { InternalPageRouter } from '../src/renderer/src/components/pages/InternalPageRouter';
import { SyncSection } from '../src/renderer/src/components/settings/SyncSection';

function SyncUiTestWrapper({
  children,
  api: customApi,
  tabs = [],
}: {
  children: React.ReactNode;
  api?: AetherAPI;
  tabs?: Tab[];
}) {
  const api = React.useMemo(() => customApi ?? createPreviewFallbackAPI(), [customApi]);
  const [settings] = useState<BrowserSettings>({
    ...DEFAULT_SETTINGS,
    language: 'en',
  });
  const [accentId, setAccentId] = useState('indigo');
  const [customAccentHex, setCustomAccentHex] = useState('#6366f1');

  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings,
          accentId,
          setAccentId,
          customAccentHex,
          setCustomAccentHex,
          hydrated: true,
        }}
      >
        <TabsCoreContext.Provider
          value={{
            ready: true,
            tabs,
            workspaceTabs: tabs,
            activeTabId: tabs[0]?.id ?? null,
            activeTab: tabs[0] ?? null,
            workspaces: DEFAULT_WORKSPACES,
            activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
            activeWorkspace: DEFAULT_WORKSPACES[0]!,
            tabGroups: [],
            splitView: {
              enabled: false,
              leftTabId: null,
              rightTabId: null,
              activePane: 'left',
              ratio: 0.5,
            },
            uncleanShutdown: false,
            dismissCrashBanner: vi.fn(),
            openInternalPage: vi.fn(async () => {}),
            toggleReaderMode: vi.fn(async () => {}),
            closeTabsToRight: vi.fn(async () => 0),
          }}
        >
          <AppUpdateContext.Provider
            value={{
              updateState: DEFAULT_APP_UPDATE_STATE,
              checkForUpdates: async () => DEFAULT_APP_UPDATE_STATE,
              downloadUpdate: async () => DEFAULT_APP_UPDATE_STATE,
              installAndRestart: async () => true,
              bannerDismissed: false,
              dismissBanner: vi.fn(),
            }}
          >
            <ToastListContext.Provider value={{ toasts: [] }}>
              <ToastActionsContext.Provider value={{ showToast: vi.fn(), dismissToast: vi.fn() }}>
                <I18nProvider>{children}</I18nProvider>
              </ToastActionsContext.Provider>
            </ToastListContext.Provider>
          </AppUpdateContext.Provider>
        </TabsCoreContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('v2.9 Sync Onboarding UI, InternalPageRouter & i18n Parity', () => {
  beforeEach(async () => {
    resetAetherAPICache();
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('routes aether://settings?section=sync through InternalPageRouter to SyncSection', async () => {
    render(
      <SyncUiTestWrapper>
        <InternalPageRouter url="aether://settings?section=sync" />
      </SyncUiTestWrapper>
    );

    expect(
      await screen.findByText(translateCached('en', 'sync.title'), undefined, { timeout: 5000 })
    ).toBeTruthy();
    expect(
      await screen.findByText(translateCached('en', 'sync.step1Title'), undefined, {
        timeout: 5000,
      })
    ).toBeTruthy();
    expect(screen.queryByText(translateCached('en', 'sync.step2Title'))).toBeNull();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /Tier 3/i }));
    });
    expect(screen.getByText(translateCached('en', 'sync.step2Title'))).toBeTruthy();
  });

  it('renders 2-step onboarding with collapsible Advanced section collapsed on initial setup', async () => {
    const api = createPreviewFallbackAPI();

    render(
      <SyncUiTestWrapper api={api}>
        <SyncSection />
      </SyncUiTestWrapper>
    );

    expect(await screen.findByText(translateCached('en', 'sync.step1Title'))).toBeTruthy();
    expect(screen.queryByText(translateCached('en', 'sync.step2Title'))).toBeNull();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /Tier 3/i }));
    });
    expect(screen.getByText(translateCached('en', 'sync.step2Title'))).toBeTruthy();

    const advToggle = screen.getByRole('button', {
      name: translateCached('en', 'sync.advancedToggle'),
    });
    expect(advToggle.getAttribute('aria-expanded')).toBe('false');
    expect(
      screen.queryByRole('switch', { name: translateCached('en', 'sync.colBookmarks') })
    ).toBeNull();
    expect(
      screen.queryByRole('button', { name: translateCached('en', 'sync.exportBundleBtn') })
    ).toBeNull();

    fireEvent.click(advToggle);
    expect(advToggle.getAttribute('aria-expanded')).toBe('true');
    expect(
      screen.getByRole('switch', { name: translateCached('en', 'sync.colBookmarks') })
    ).toBeTruthy();
    expect(
      screen.getByRole('button', { name: translateCached('en', 'sync.exportBundleBtn') })
    ).toBeTruthy();

    fireEvent.click(advToggle);
    expect(advToggle.getAttribute('aria-expanded')).toBe('false');
    expect(
      screen.queryByRole('switch', { name: translateCached('en', 'sync.colBookmarks') })
    ).toBeNull();
  });

  it('toggles automatic background sync via api.sync.configure({ autoSyncEnabled })', async () => {
    const api = createPreviewFallbackAPI();
    let currentStatus: SyncStatus = {
      configured: true,
      deviceId: 'dev-1',
      namespaceId: 'ns-1',
      revision: 2,
      collections: {
        bookmarks: true,
        settings: true,
        workspaces: true,
        readingList: true,
      },
      endpointUrl: 'https://sync.example.com',
      hasBearerToken: true,
      unauthenticatedEndpoint: false,
      autoSyncEnabled: false,
      lastSyncAt: null,
      lastError: null,
      syncing: false,
    };

    vi.spyOn(api.sync, 'getStatus').mockImplementation(async () => ({ ...currentStatus }));
    const configureSpy = vi
      .spyOn(api.sync, 'configure')
      .mockImplementation(async (patch: SyncConfigPatch) => {
        if (patch.autoSyncEnabled !== undefined) {
          currentStatus = { ...currentStatus, autoSyncEnabled: patch.autoSyncEnabled };
        }
        return { ...currentStatus };
      });

    render(
      <SyncUiTestWrapper api={api}>
        <SyncSection />
      </SyncUiTestWrapper>
    );

    const autoSyncSwitch = (await screen.findByRole('switch', {
      name: translateCached('en', 'sync.autoSyncLabel'),
    })) as HTMLButtonElement;
    expect(autoSyncSwitch.getAttribute('aria-checked')).toBe('false');

    await act(async () => {
      fireEvent.click(autoSyncSwitch);
    });
    expect(configureSpy).toHaveBeenCalledWith({ autoSyncEnabled: true });
    await waitFor(() => {
      expect(autoSyncSwitch.getAttribute('aria-checked')).toBe('true');
    });

    await act(async () => {
      fireEvent.click(autoSyncSwitch);
    });
    expect(configureSpy).toHaveBeenCalledWith({ autoSyncEnabled: false });
    await waitFor(() => {
      expect(autoSyncSwitch.getAttribute('aria-checked')).toBe('false');
    });
  });

  it('shows unauthenticated endpoint warning when BYOS URL is set without bearer token and hides it when authenticated', async () => {
    const api = createPreviewFallbackAPI();
    let currentStatus: SyncStatus = {
      configured: true,
      deviceId: 'dev-1',
      namespaceId: 'ns-1',
      revision: 1,
      collections: {
        bookmarks: true,
        settings: true,
        workspaces: true,
        readingList: true,
      },
      endpointUrl: 'https://sync.example.com',
      hasBearerToken: false,
      unauthenticatedEndpoint: true,
      autoSyncEnabled: false,
      lastSyncAt: null,
      lastError: null,
      syncing: false,
    };

    vi.spyOn(api.sync, 'getStatus').mockImplementation(async () => ({ ...currentStatus }));
    vi.spyOn(api.sync, 'configure').mockImplementation(async (patch: SyncConfigPatch) => {
      const hasToken = patch.bearerToken
        ? patch.bearerToken.trim().length > 0
        : currentStatus.hasBearerToken;
      currentStatus = {
        ...currentStatus,
        hasBearerToken: hasToken,
        unauthenticatedEndpoint: Boolean(currentStatus.endpointUrl) && !hasToken,
      };
      return { ...currentStatus };
    });

    render(
      <SyncUiTestWrapper api={api}>
        <SyncSection />
      </SyncUiTestWrapper>
    );

    const warning = await screen.findByTestId('sync-unauthenticated-warning');
    expect(warning.textContent).toContain(translateCached('en', 'sync.unauthenticatedWarning'));

    fireEvent.change(screen.getByLabelText(translateCached('en', 'sync.bearerTokenLabel')), {
      target: { value: 'secret-token-xyz' },
    });
    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'sync.saveEndpointBtn') })
      );
    });

    await waitFor(() => {
      expect(screen.queryByTestId('sync-unauthenticated-warning')).toBeNull();
    });
  });
});
