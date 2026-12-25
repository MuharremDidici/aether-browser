// @vitest-environment happy-dom
import React, { useState } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { IPC_EVENTS, IPC_INVOKE, type AetherAPI } from '@shared/ipc';
import {
  DEFAULT_SETTINGS,
  DEFAULT_WORKSPACES,
} from '@shared/constants';
import type { BrowserSettings, Tab } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import {
  createNativeRustAPI,
  resetNativeTransportRefs,
  type NativeIpcWindow,
} from '../src/renderer/src/services/nativeTransport';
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
import { SyncSection } from '../src/renderer/src/components/settings/SyncSection';
import { SettingsPage } from '../src/renderer/src/components/pages/SettingsPage';

function SyncTestWrapper({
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
                <ToastActionsContext.Provider
                  value={{ showToast: vi.fn(), dismissToast: vi.fn() }}
                >
                  <I18nProvider>{children}</I18nProvider>
                </ToastActionsContext.Provider>
              </ToastListContext.Provider>
            </AppUpdateContext.Provider>
          </TabsCoreContext.Provider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
  );
}

describe('v2.8 Zero-Knowledge E2EE Sync (SyncSection & SettingsPage)', () => {
  beforeEach(async () => {
    resetAetherAPICache();
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    resetNativeTransportRefs();
    vi.restoreAllMocks();
  });

  it('wires SettingsPage ?section=sync and lazy-renders SyncSection', async () => {
    render(
      <SyncTestWrapper>
        <SettingsPage url="aether://settings?section=sync" />
      </SyncTestWrapper>
    );

    expect(await screen.findByText(translateCached('en', 'sync.title'))).toBeTruthy();
    expect(
      screen.getAllByText(translateCached('en', 'sync.privacyBadge')).length
    ).toBeGreaterThanOrEqual(1);
  });

  it('enforces >= 12 char passphrase, generates 256-bit recovery secret, and supports disconnect', async () => {
    const api = createPreviewFallbackAPI();
    const setupSpy = vi.spyOn(api.sync, 'setupKey');
    const disconnectSpy = vi.spyOn(api.sync, 'disconnect');

    render(
      <SyncTestWrapper api={api}>
        <SyncSection />
      </SyncTestWrapper>
    );

    const passInput = screen.getByLabelText(
      translateCached('en', 'sync.passphraseLabel')
    ) as HTMLInputElement;
    const saveKeyBtn = screen.getByRole('button', {
      name: translateCached('en', 'sync.setupPassphraseBtn'),
    }) as HTMLButtonElement;

    expect(saveKeyBtn.disabled).toBe(true);
    fireEvent.change(passInput, { target: { value: 'too-short' } });
    expect(saveKeyBtn.disabled).toBe(true);

    fireEvent.change(passInput, { target: { value: 'correct-horse-battery' } });
    expect(saveKeyBtn.disabled).toBe(false);

    await act(async () => {
      fireEvent.click(saveKeyBtn);
    });
    expect(setupSpy).toHaveBeenCalledWith('correct-horse-battery', false);
    expect(await screen.findByText(translateCached('en', 'sync.statusConfigured'))).toBeTruthy();

    // Generate 256-bit recovery secret
    const genBtn = screen.getByRole('button', {
      name: translateCached('en', 'sync.generateRecoveryBtn'),
    });
    await act(async () => {
      fireEvent.click(genBtn);
    });
    expect(setupSpy).toHaveBeenCalledWith('', true);
    expect(await screen.findByText(/AETHER-11223344/)).toBeTruthy();

    // Disconnect sync
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'sync.disconnectBtn') })
    );
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.confirm') }));
    });
    expect(disconnectSpy).toHaveBeenCalledWith(true);
    expect(await screen.findByText(translateCached('en', 'sync.statusUnconfigured'))).toBeTruthy();
  });

  it('toggles selective collections, exports/imports bundles, and validates BYOS HTTPS endpoints', async () => {
    const api = createPreviewFallbackAPI();
    await api.sync.setupKey('my-strong-sync-passphrase', false);
    const configSpy = vi.spyOn(api.sync, 'configure');
    const exportSpy = vi.spyOn(api.sync, 'exportBundle');
    const importSpy = vi.spyOn(api.sync, 'importBundle');
    const runSpy = vi.spyOn(api.sync, 'runNow');

    render(
      <SyncTestWrapper api={api}>
        <SyncSection />
      </SyncTestWrapper>
    );

    await waitFor(() => {
      expect(screen.getByText(translateCached('en', 'sync.statusConfigured'))).toBeTruthy();
    });

    // Toggle bookmarks collection
    const bmSwitch = screen.getByRole('switch', {
      name: translateCached('en', 'sync.colBookmarks'),
    });
    await act(async () => {
      fireEvent.click(bmSwitch);
    });
    expect(configSpy).toHaveBeenCalledWith({ collections: { bookmarks: false } });

    // Export & Import bundle
    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'sync.exportBundleBtn') })
      );
    });
    expect(exportSpy).toHaveBeenCalledWith('', undefined);

    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'sync.importBundleBtn') })
      );
    });
    expect(importSpy).toHaveBeenCalledWith('', undefined);

    // Switch to Tier 3 BYOS to configure custom HTTPS endpoint
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /Tier 3/i }));
    });
    // Reject non-HTTPS BYOS endpoint client-side
    const epInput = screen.getByLabelText(translateCached('en', 'sync.endpointLabel'));
    fireEvent.change(epInput, { target: { value: 'http://insecure.example.com' } });
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'sync.saveEndpointBtn') })
    );
    expect(await screen.findByRole('alert')).toBeTruthy();
    expect(runSpy).not.toHaveBeenCalled();

    // Save valid HTTPS endpoint + token and run sync
    fireEvent.change(epInput, { target: { value: 'https://sync.example.com' } });
    fireEvent.change(screen.getByLabelText(translateCached('en', 'sync.bearerTokenLabel')), {
      target: { value: 'tok-secret-123' },
    });
    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'sync.saveEndpointBtn') })
      );
    });
    expect(configSpy).toHaveBeenCalledWith({
      endpointUrl: 'https://sync.example.com',
      bearerToken: 'tok-secret-123',
    });

    await act(async () => {
      fireEvent.click(
        screen.getByRole('button', { name: translateCached('en', 'sync.syncNowBtn') })
      );
    });
    expect(runSpy).toHaveBeenCalledTimes(1);
  });

  it('invokes all sync IPC channels and subscribes to event:sync-status-updated in nativeTransport', async () => {
    const posted: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const mockWin: NativeIpcWindow = {
      ipc: {
        postMessage(raw: string) {
          const msg = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          posted.push(msg);
          queueMicrotask(() => {
            mockWin.__aetherResolve?.(msg.id, true, {
              configured: true,
              deviceId: 'dev-1',
              namespaceId: 'abc',
              revision: 1,
              collections: {
                bookmarks: true,
                settings: true,
                workspaces: true,
                readingList: true,
              },
              endpointUrl: null,
              hasBearerToken: false,
              lastSyncAt: null,
              lastError: null,
              syncing: false,
            });
          });
        },
      },
    };

    const nativeApi = createNativeRustAPI(mockWin.ipc!, mockWin);
    const statusSpy = vi.fn();
    const unsub = nativeApi.on.syncStatusUpdated(statusSpy);
    mockWin.__aetherEmit?.(IPC_EVENTS.SYNC_STATUS_UPDATED, { configured: true });
    expect(statusSpy).toHaveBeenCalledWith({ configured: true });
    unsub();

    await nativeApi.sync.getStatus();
    await nativeApi.sync.setupKey('my-passphrase-123', false);
    await nativeApi.sync.configure({ endpointUrl: 'https://sync.example.com' });
    await nativeApi.sync.exportBundle('C:\\tmp\\b.aethersync');
    await nativeApi.sync.importBundle('C:\\tmp\\b.aethersync');
    await nativeApi.sync.runNow();
    await nativeApi.sync.disconnect(true);

    expect(posted.map((p) => p.channel)).toEqual([
      IPC_INVOKE.SYNC_GET_STATUS,
      IPC_INVOKE.SYNC_SETUP_KEY,
      IPC_INVOKE.SYNC_CONFIGURE,
      IPC_INVOKE.SYNC_EXPORT_BUNDLE,
      IPC_INVOKE.SYNC_IMPORT_BUNDLE,
      IPC_INVOKE.SYNC_RUN_NOW,
      IPC_INVOKE.SYNC_DISCONNECT,
    ]);
  });
});
