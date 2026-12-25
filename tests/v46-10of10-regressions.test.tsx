// @vitest-environment happy-dom
import React, { useContext } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import { IPC_INVOKE } from '@shared/ipc';
import type { AetherAPI } from '@shared/ipc';
import type {
  AetherModManifest,
  BrowserSettings,
  InstalledExtension,
  PwaManifestSummary,
  SiteBoostConfig,
  Tab,
  TabFolder,
  TabGroup,
  Workspace,
} from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { createNativeSystemDomain } from '../src/renderer/src/services/nativeTransport/system';
import { createNativeTabsDomain } from '../src/renderer/src/services/nativeTransport/tabs';
import {
  ApiContext,
  BookmarksActionsContext,
  BoostsContext,
  ExtensionsContext,
  OmniboxOverlayDispatchContext,
  OverlayCoreContext,
  PermissionPromptContext,
  SettingsCoreContext,
  SettingsDispatchContext,
  SidebarAppContext,
  TabsCoreContext,
  TabsRefContext,
  ToastActionsContext,
  TunnelContext,
  WindowStateContext,
} from '../src/renderer/src/store/contexts';
import { SettingsProvider } from '../src/renderer/src/store/providers/SettingsProvider';
import { ExtensionsProvider } from '../src/renderer/src/store/providers/ExtensionsProvider';
import {
  OmniboxOverlayProvider,
  OverlayProvider,
  PwaAppsContext,
  useInstalledPwas,
} from '../src/renderer/src/store/providers/OverlayProviders';
import { ToggleSwitch } from '../src/renderer/src/components/ToggleSwitch';
import { WorkspacePopover } from '../src/renderer/src/components/popovers/WorkspacePopover';
import { BrowserMenuPopover } from '../src/renderer/src/components/popovers/BrowserMenuPopover';
import { VisualTabSwitcher } from '../src/renderer/src/components/VisualTabSwitcher';
import { TabGroupContextMenu } from '../src/renderer/src/components/TabGroupContextMenu';
import { ModsManagerCard } from '../src/renderer/src/components/settings/theme/ModsManagerCard';
import { ThemePresetsCard } from '../src/renderer/src/components/settings/theme/ThemePresetsCard';
import { AiPhase4Card } from '../src/renderer/src/components/settings/ai-import/AiPhase4Card';
import { VaultPasskeysTab } from '../src/renderer/src/components/pages/vault/VaultPasskeysTab';
import { VaultCardsTab } from '../src/renderer/src/components/pages/vault/VaultCardsTab';
import type { VaultCardsController } from '../src/renderer/src/components/pages/vault/useVaultCards';
import { ShellShortcutController } from '../src/renderer/src/shell/ShellShortcutController';
import * as themeUtils from '../src/renderer/src/utils/theme';

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeTab(id: string, title: string, url: string, ws = 'ws-default'): Tab {
  return {
    id,
    title,
    url,
    favicon: '',
    isLoading: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isPrivate: false,
    isHibernated: false,
    canGoBack: false,
    canGoForward: false,
    groupId: null,
    workspaceId: ws,
    memoryKB: 42000,
    cpuPercent: 0,
    lastActiveAt: Date.now(),
    zoomFactor: 1,
  };
}

function makeBoost(origin: string, css: string): SiteBoostConfig {
  return {
    host: origin,
    enabled: true,
    forceDark: false,
    fontScale: 100,
    sepiaTint: false,
    grayscale: false,
    hideImages: false,
    hiddenSelectors: [],
    customCss: css,
  };
}

describe('v4.6.0 10/10 Behavioral Regressions', () => {
  beforeEach(async () => {
    document.documentElement.dir = 'ltr';
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    resetLocaleCache();
    document.documentElement.dir = 'ltr';
  });

  it('1. ToggleSwitch applies RTL thumb transforms for sm and md sizes', () => {
    const { container, rerender } = render(
      <ToggleSwitch checked={true} onChange={() => {}} size="sm" ariaLabel="sm-on" />
    );
    const thumbSmOn = container.querySelector('span')!;
    expect(thumbSmOn.className).toContain('rtl:-translate-x-[16px]');

    rerender(<ToggleSwitch checked={false} onChange={() => {}} size="sm" ariaLabel="sm-off" />);
    expect(container.querySelector('span')!.className).toContain('rtl:-translate-x-[2px]');

    rerender(<ToggleSwitch checked={true} onChange={() => {}} size="md" ariaLabel="md-on" />);
    expect(container.querySelector('span')!.className).toContain('rtl:-translate-x-[20px]');
  });

  it('2. SettingsProvider passes micaBackdrop, clears featureCapabilitiesOverride with null, and guards resetSiteBoost rollback race', async () => {
    const applySpy = vi.spyOn(themeUtils, 'applyThemeToDocument');
    const baseApi = createPreviewFallbackAPI();
    const updateSpy = vi.fn().mockImplementation(async (patch: Partial<BrowserSettings>) => ({
      ...DEFAULT_SETTINGS,
      ...patch,
    }));
    const deleteGate = deferred<void>();
    const saveSpy = vi.fn().mockResolvedValue(undefined);
    const deleteSpy = vi.fn().mockImplementation(() => deleteGate.promise);

    const api: AetherAPI = {
      ...baseApi,
      settings: {
        ...baseApi.settings,
        get: vi.fn().mockResolvedValue({ ...DEFAULT_SETTINGS, micaBackdrop: true }),
        update: updateSpy,
      },
      boosts: {
        ...baseApi.boosts,
        list: vi.fn().mockResolvedValue({ 'https://a.example': makeBoost('https://a.example', 'body{color:red}') }),
        save: saveSpy,
        delete: deleteSpy,
        apply: vi.fn().mockResolvedValue(undefined),
      },
    };

    let ctxRef: React.ContextType<typeof SettingsCoreContext> | null = null;
    let boostsRef: React.ContextType<typeof BoostsContext> | null = null;
    let dispatchRef: React.ContextType<typeof SettingsDispatchContext> | null = null;
    const Probe = () => {
      ctxRef = useContext(SettingsCoreContext);
      boostsRef = useContext(BoostsContext);
      dispatchRef = useContext(SettingsDispatchContext);
      return <div>ready</div>;
    };

    render(
      <ApiContext.Provider value={api}>
        <SettingsProvider api={api}>
          <Probe />
        </SettingsProvider>
      </ApiContext.Provider>
    );

    await act(async () => {
      dispatchRef!.setSettings({ ...DEFAULT_SETTINGS, micaBackdrop: true });
      dispatchRef!.markSettingsHydrated?.();
    });
    await waitFor(() => expect(applySpy).toHaveBeenCalled());
    expect(
      applySpy.mock.calls.some(
        (call) =>
          typeof call[0] === 'object' &&
          call[0] !== null &&
          (call[0] as unknown as { micaBackdrop?: boolean }).micaBackdrop === true
      )
    ).toBe(true);

    await act(async () => {
      await ctxRef!.applyPersonaPreset?.('minimal');
    });
    expect(updateSpy).toHaveBeenCalledWith(
      expect.objectContaining({ featureCapabilitiesOverride: null })
    );

    // Start delete, supersede with a newer save before delete fails -> stale rollback must NOT restore old entry
    let deleteErr: unknown = null;
    await act(async () => {
      const pDel = boostsRef!.resetSiteBoost('https://a.example', 't1').catch((e) => {
        deleteErr = e;
      });
      await boostsRef!.updateSiteBoost('https://a.example', makeBoost('https://a.example', 'body{color:blue}'));
      saveSpy.mockClear();
      deleteGate.reject(new Error('delete-failed'));
      await pDel;
    });
    expect(deleteErr).toBeInstanceOf(Error);
    expect(saveSpy).not.toHaveBeenCalled();
  });

  it('3. ExtensionsProvider preserves authoritative install manifest across concurrent background list()', async () => {
    const baseApi = createPreviewFallbackAPI();
    const listGate = deferred<{ version: number; extensions: InstalledExtension[] }>();
    const installedExt: InstalledExtension = {
      id: 'ext-new',
      name: 'New Ext',
      version: '1.0.0',
      description: 'Test extension',
      enabled: true,
      manifestVersion: 3,
      permissions: [],
      installPath: 'C:/ext-new',
      installedAt: Date.now(),
    };
    const api: AetherAPI = {
      ...baseApi,
      extensions: {
        ...baseApi.extensions,
        list: vi.fn().mockImplementation(() => listGate.promise),
        installUnpacked: vi.fn().mockResolvedValue({
          ok: true,
          extension: installedExt,
          manifest: { version: 1, extensions: [installedExt] },
        }),
      },
    };

    const Probe = () => {
      const extCtx = useContext(ExtensionsContext)!;
      return (
        <div>
          <span data-testid="ext-count">{extCtx.extensions.length}</span>
          <button type="button" onClick={() => void extCtx.refreshExtensions()}>
            refresh
          </button>
          <button type="button" onClick={() => void extCtx.installUnpackedExtension('C:/ext-new')}>
            install
          </button>
        </div>
      );
    };

    render(
      <ApiContext.Provider value={api}>
        <ExtensionsProvider api={api}>
          <Probe />
        </ExtensionsProvider>
      </ApiContext.Provider>
    );

    fireEvent.click(screen.getByRole('button', { name: 'refresh' }));
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'install' }));
    });
    await waitFor(() => expect(screen.getByTestId('ext-count').textContent).toBe('1'));

    await act(async () => {
      listGate.resolve({ version: 1, extensions: [] });
    });
    expect(screen.getByTestId('ext-count').textContent).toBe('1');
  });

  it('4. OverlayProviders hydrates installedPwas via pwa.list() on mount', async () => {
    const baseApi = createPreviewFallbackAPI();
    const pwaItem: PwaManifestSummary = {
      appId: 'app-docs',
      manifestUrl: 'https://docs.example.com/manifest.json',
      name: 'Docs App',
      shortName: 'Docs',
      startUrl: 'https://docs.example.com/',
      scope: 'https://docs.example.com/',
      display: 'standalone',
      windowControlsOverlay: false,
      themeColor: '#6366f1',
      workspaceId: 'ws-default',
      installedAt: Date.now(),
    };
    const pwaList = vi.fn().mockResolvedValue([pwaItem]);
    const api: AetherAPI = {
      ...baseApi,
      pwa: { ...baseApi.pwa!, list: pwaList },
    };

    const Probe = () => {
      const apps = useInstalledPwas();
      return <div data-testid="pwas">{apps.map((a) => a.name).join(',')}</div>;
    };

    render(
      <ApiContext.Provider value={api}>
        <SettingsCoreContext.Provider
          value={{
            settings: DEFAULT_SETTINGS,
            boosts: {},
            updateSetting: async () => {},
            updateSettings: async () => {},
            applyPersonaPreset: async () => {},
            updateSiteBoost: async () => {},
            resetSiteBoost: async () => {},
          } as unknown as React.ContextType<typeof SettingsCoreContext>}
        >
          <OmniboxOverlayProvider>
            <OverlayProvider api={api}>
              <Probe />
            </OverlayProvider>
          </OmniboxOverlayProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );

    await waitFor(() => expect(pwaList).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByTestId('pwas').textContent).toBe('Docs App'));
  });

  it('5. nativeTransport normalizes mods:save, tabs:archive-today, and folders:upsert/delete envelopes', async () => {
    const mod: AetherModManifest = {
      id: 'mod-1',
      name: 'Compact',
      version: '1.0.0',
      enabled: true,
      tokens: { '--mod-radius-scale': '1.1' },
    };
    const folder: TabFolder = {
      id: 'fld-1',
      name: 'Research',
      workspaceId: 'ws-default',
      collapsed: false,
      order: 0,
    };

    const sysInvoke = vi
      .fn()
      .mockResolvedValueOnce([mod])
      .mockResolvedValueOnce({ mods: [mod] });
    const sys = createNativeSystemDomain(sysInvoke, () => {});
    expect(await sys.mods.save(mod)).toEqual([mod]);
    expect(await sys.mods.save(mod)).toEqual([mod]);
    expect(sysInvoke).toHaveBeenCalledWith(IPC_INVOKE.MODS_SAVE, mod);

    const tabsInvoke = vi
      .fn()
      .mockResolvedValueOnce({ count: 3 })
      .mockResolvedValueOnce({ archivedCount: 5, count: 2 })
      .mockResolvedValueOnce([folder])
      .mockResolvedValueOnce({ folders: [folder] })
      .mockResolvedValueOnce({ folders: [] });
    const tabsDomain = createNativeTabsDomain(tabsInvoke);
    expect(await tabsDomain.tabs.archiveToday?.(12)).toBe(3);
    expect(tabsInvoke).toHaveBeenCalledWith(IPC_INVOKE.TABS_ARCHIVE_TODAY, {
      olderThanHours: 12,
      maxAgeMs: 12 * 3_600_000,
    });
    expect(await tabsDomain.tabs.archiveToday?.(24)).toBe(5);
    expect(await tabsDomain.folders.upsert(folder)).toEqual([folder]);
    expect(await tabsDomain.folders.upsert(folder)).toEqual([folder]);
    expect(await tabsDomain.folders.delete(folder.id)).toEqual([]);
  });

  it('6. WorkspacePopover omits redacted customProxyUrl, warns on empty proxy, exposes biometricAutoLockMinutes, and catches blur-lock errors', async () => {
    const baseApi = createPreviewFallbackAPI();
    const setLane = vi.fn().mockResolvedValue({ ok: true });
    const wsUpdate = vi
      .fn()
      .mockRejectedValueOnce(new Error('bio-fail'))
      .mockResolvedValue({ ...DEFAULT_WORKSPACES[0]!, id: 'ws-work', name: 'Work' });
    const showToast = vi.fn();
    const ws: Workspace = { ...DEFAULT_WORKSPACES[0]!, id: 'ws-work', name: 'Work' };

    const api: AetherAPI = {
      ...baseApi,
      tunnel: { ...baseApi.tunnel, setWorkspaceLane: setLane },
      workspaces: { ...baseApi.workspaces, update: wsUpdate },
    };

    const renderWs = (customProxyUrl: string) =>
      render(
        <ApiContext.Provider value={api}>
          <SettingsCoreContext.Provider
            value={{
              settings: {
                ...DEFAULT_SETTINGS,
                tunnel: { ...DEFAULT_SETTINGS.tunnel, customProxyUrl },
              },
              boosts: {},
              updateSetting: async () => {},
              updateSettings: async () => {},
              applyPersonaPreset: async () => {},
              updateSiteBoost: async () => {},
              resetSiteBoost: async () => {},
            } as unknown as React.ContextType<typeof SettingsCoreContext>}
          >
            <I18nProvider>
              <ToastActionsContext.Provider value={{ showToast, dismissToast: () => {} }}>
                <TabsCoreContext.Provider
                  value={{
                    tabs: [makeTab('t1', 'Home', 'https://example.com', ws.id)],
                    tabGroups: [],
                    workspaces: [ws],
                    activeTabId: 't1',
                    activeTab: makeTab('t1', 'Home', 'https://example.com', ws.id),
                    activeWorkspaceId: ws.id,
                    activeWorkspace: ws,
                    openInternalPage: async () => {},
                  } as unknown as React.ContextType<typeof TabsCoreContext>}
                >
                  <OverlayCoreContext.Provider
                    value={{
                      activePopover: 'workspace',
                      setActivePopover: () => {},
                      closeAllOverlays: () => {},
                    } as unknown as React.ContextType<typeof OverlayCoreContext>}
                  >
                    <WorkspacePopover />
                  </OverlayCoreContext.Provider>
                </TabsCoreContext.Provider>
              </ToastActionsContext.Provider>
            </I18nProvider>
          </SettingsCoreContext.Provider>
        </ApiContext.Provider>
      );

    // Case A: empty customProxyUrl triggers missing hint toast
    const r1 = renderWs('');
    const routeSelect1 = screen.getByLabelText(/Network Lane/i);
    fireEvent.change(routeSelect1, { target: { value: 'custom-proxy' } });
    await waitFor(() =>
      expect(showToast).toHaveBeenCalledWith(
        expect.stringMatching(/Configure a custom proxy URL/i),
        'error'
      )
    );
    expect(screen.getByLabelText(/Auto-lock after inactivity/i)).toBeTruthy();

    // Check biometricLockOnBlur rejection is caught cleanly with toast
    const blurCheckbox = screen.getByRole('checkbox', { name: /Auto-lock when window loses focus/i });
    fireEvent.click(blurCheckbox);
    await waitFor(() => expect(wsUpdate).toHaveBeenCalledWith('ws-work', { biometricLockOnBlur: true }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('Action could not be completed', 'error'));
    r1.unmount();

    // Case B: redacted ***:*** customProxyUrl is omitted when calling setWorkspaceLane
    renderWs('http://***:***@proxy.example.com:8080');
    fireEvent.change(screen.getByLabelText(/Network Lane/i), {
      target: { value: 'custom-proxy' },
    });
    await waitFor(() => expect(setLane).toHaveBeenCalled());
    const callArg = setLane.mock.calls[0]?.[0] as Record<string, unknown>;
    expect(callArg.mode).toBe('custom-proxy');
    expect('customProxyUrl' in callArg).toBe(false);
  });

  it('7. ShellShortcutController blocks Ctrl+Shift+K inside editable inputs and honors shortcutOverrides on aliases', async () => {
    const baseApi = createPreviewFallbackAPI();
    const setCommandPaletteOpen = vi.fn();
    const reloadSpy = vi.fn().mockResolvedValue(undefined);
    const api: AetherAPI = {
      ...baseApi,
      tabs: { ...baseApi.tabs, reload: reloadSpy },
    };

    render(
      <ApiContext.Provider value={api}>
        <SettingsCoreContext.Provider
          value={{
            settings: {
              ...DEFAULT_SETTINGS,
              shortcutOverrides: { 'nav.reload': 'Ctrl+Alt+R' },
            },
            boosts: {},
          } as unknown as React.ContextType<typeof SettingsCoreContext>}
        >
          <I18nProvider>
            <TabsCoreContext.Provider
              value={{
                tabs: [makeTab('t1', 'Doc', 'https://example.com')],
                activeTabId: 't1',
                activeTab: makeTab('t1', 'Doc', 'https://example.com'),
                workspaces: DEFAULT_WORKSPACES,
                activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
                splitView: { enabled: false, leftTabId: null, rightTabId: null, ratio: 0.5 },
              } as unknown as React.ContextType<typeof TabsCoreContext>}
            >
              <OverlayCoreContext.Provider
                value={{
                  activePopover: 'none',
                  setActivePopover: () => {},
                  commandPaletteOpen: false,
                  setCommandPaletteOpen,
                  findBarOpen: false,
                  setFindBarOpen: () => {},
                  closeAllOverlays: () => {},
                  glance: {
                    open: false,
                    url: null,
                    title: null,
                    sourceTabId: null,
                    loading: false,
                  },
                } as unknown as React.ContextType<typeof OverlayCoreContext>}
              >
                <ToastActionsContext.Provider value={{ showToast: () => {}, dismissToast: () => {} }}>
                  <WindowStateContext.Provider
                    value={{
                      windowState: { isFullScreen: false, isMaximized: false, isAlwaysOnTop: false },
                    } as unknown as React.ContextType<typeof WindowStateContext>}
                  >
                    <TabsRefContext.Provider value={{ current: [makeTab('t1', 'Doc', 'https://example.com')] }}>
                      <BookmarksActionsContext.Provider
                        value={{ refreshBookmarks: async () => {} } as unknown as React.ContextType<typeof BookmarksActionsContext>}
                      >
                        <OmniboxOverlayDispatchContext.Provider
                          value={{
                            setOmniboxDropdownOpen: () => {},
                            focusOmnibox: () => {},
                            omniboxDropdownOpenRef: { current: false },
                          }}
                        >
                          <PermissionPromptContext.Provider
                            value={{
                              currentPrompt: null,
                              pendingCount: 0,
                              respondPermissionPrompt: async () => {},
                              dismissPermissionPrompt: async () => {},
                            } as unknown as React.ContextType<typeof PermissionPromptContext>}
                          >
                            <SidebarAppContext.Provider
                              value={{
                                sidebarAppState: { open: false, appId: null, url: null },
                                closeSidebarApp: async () => {},
                              } as unknown as React.ContextType<typeof SidebarAppContext>}
                            >
                              <BoostsContext.Provider
                                value={{
                                  boosts: {},
                                  updateSiteBoost: async () => {},
                                  resetSiteBoost: async () => {},
                                }}
                              >
                                <ShellShortcutController />
                              </BoostsContext.Provider>
                            </SidebarAppContext.Provider>
                          </PermissionPromptContext.Provider>
                        </OmniboxOverlayDispatchContext.Provider>
                      </BookmarksActionsContext.Provider>
                    </TabsRefContext.Provider>
                  </WindowStateContext.Provider>
                  <input aria-label="editor" />
                </ToastActionsContext.Provider>
              </OverlayCoreContext.Provider>
            </TabsCoreContext.Provider>
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );

    const input = screen.getByLabelText('editor');
    fireEvent.keyDown(input, { key: 'K', ctrlKey: true, shiftKey: true });
    expect(setCommandPaletteOpen).not.toHaveBeenCalled();

    // F5 should yield to explicit override on nav.reload
    fireEvent.keyDown(window, { key: 'F5' });
    expect(reloadSpy).not.toHaveBeenCalled();
  });

  it('8. VisualTabSwitcher preserves selected tab across board<->grid toggle and inverts arrows in RTL', () => {
    const baseApi = createPreviewFallbackAPI();
    const tabs = [
      makeTab('t1', 'First', 'https://one.example'),
      makeTab('t2', 'Second', 'https://two.example'),
    ];
    document.documentElement.dir = 'rtl';

    render(
      <ApiContext.Provider value={baseApi}>
        <SettingsCoreContext.Provider value={{ settings: DEFAULT_SETTINGS } as unknown as React.ContextType<typeof SettingsCoreContext>}>
          <I18nProvider>
            <ToastActionsContext.Provider value={{ showToast: () => {}, dismissToast: () => {} }}>
              <TabsCoreContext.Provider
                value={{
                  tabs,
                  tabGroups: [],
                  workspaces: DEFAULT_WORKSPACES,
                  activeTabId: 't2',
                  activeTab: tabs[1],
                  activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
                } as unknown as React.ContextType<typeof TabsCoreContext>}
              >
                <OverlayCoreContext.Provider
                  value={{
                    visualSwitcherOpen: true,
                    setVisualSwitcherOpen: () => {},
                  } as unknown as React.ContextType<typeof OverlayCoreContext>}
                >
                  <VisualTabSwitcher />
                </OverlayCoreContext.Provider>
              </TabsCoreContext.Provider>
            </ToastActionsContext.Provider>
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );

    const boardTab = screen.getByRole('tab', { name: /Board/i });
    const gridTab = screen.getByRole('tab', { name: /Grid/i });
    expect(boardTab.getAttribute('aria-selected')).toBe('true');

    // I18nProvider syncs dir to 'ltr' for 'en' on mount; flip to 'rtl' after mount to test live RTL arrow inversion.
    document.documentElement.dir = 'rtl';
    fireEvent.click(gridTab);
    expect(gridTab.getAttribute('aria-selected')).toBe('true');
    // In RTL, ArrowRight maps to logicalDelta = -1 (grid -> board)
    fireEvent.keyDown(gridTab, { key: 'ArrowRight' });
    expect(boardTab.getAttribute('aria-selected')).toBe('true');
    // And ArrowLeft maps to logicalDelta = +1 (board -> grid)
    fireEvent.keyDown(boardTab, { key: 'ArrowLeft' });
    expect(gridTab.getAttribute('aria-selected')).toBe('true');
  });

  it('9. VaultPasskeysTab guards stale unmount/load responses and VaultCardsTab shows single CVC label & verify hint', async () => {
    const baseApi = createPreviewFallbackAPI();
    const pkGate = deferred<Array<never>>();
    const api: AetherAPI = {
      ...baseApi,
      vault: {
        ...baseApi.vault,
        passkeysList: vi.fn().mockImplementation(() => pkGate.promise),
        sshList: vi.fn().mockResolvedValue([]),
        apiSecretsList: vi.fn().mockResolvedValue([]),
      },
    };
    const onCountsLoaded = vi.fn();
    const { unmount } = render(
      <ApiContext.Provider value={api}>
        <SettingsCoreContext.Provider value={{ settings: DEFAULT_SETTINGS } as unknown as React.ContextType<typeof SettingsCoreContext>}>
          <I18nProvider>
            <TabsCoreContext.Provider
              value={{
                workspaces: DEFAULT_WORKSPACES,
                activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
                splitView: { enabled: false, leftTabId: null, rightTabId: null, ratio: 0.5 },
              } as unknown as React.ContextType<typeof TabsCoreContext>}
            >
              <VaultPasskeysTab
                compact={false}
                onCopySecret={async () => true}
                onCountsLoaded={onCountsLoaded}
              />
            </TabsCoreContext.Provider>
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
    unmount();
    await act(async () => {
      pkGate.resolve([]);
    });
    expect(onCountsLoaded).not.toHaveBeenCalled();

    const cardsCtrl = {
      vaultCards: [
        {
          id: 'c1',
          label: 'Corp Card',
          cardholderName: 'Ada',
          last4: '4242',
          brand: 'visa',
          expMonth: 12,
          expYear: 2030,
          createdAt: Date.now(),
          updatedAt: Date.now(),
        },
      ],
      cards: [
        {
          id: 'c1',
          label: 'Corp Card',
          cardholderName: 'Ada',
          last4: '4242',
          brand: 'visa',
          expMonth: 12,
          expYear: 2030,
          createdAt: Date.now(),
          updatedAt: Date.now(),
        },
      ],
      filteredCards: [
        {
          id: 'c1',
          label: 'Corp Card',
          cardholderName: 'Ada',
          last4: '4242',
          brand: 'visa',
          expMonth: 12,
          expYear: 2030,
          createdAt: Date.now(),
          updatedAt: Date.now(),
        },
      ],
      revealedCards: { c1: { id: 'c1', label: 'Corp Card', cardholderName: 'Ada', cardNumber: '4242424242424242', cvc: '999', expMonth: 12, expYear: 2030, last4: '4242', brand: 'visa', createdAt: 0, updatedAt: 0 } },
      verifyingCardIds: {},
      requireVerifyOnReveal: true,
      showCardForm: false,
      cardEditId: null,
      confirmDeleteCardId: null,
      setConfirmDeleteCardId: () => {},
      openNewCardForm: () => {},
      openEditCardForm: () => {},
      closeCardForm: () => {},
      handleRevealCard: async () => null,
      handleDeletePaymentCard: async () => {},
    } as unknown as VaultCardsController;

    render(
      <ApiContext.Provider value={baseApi}>
        <SettingsCoreContext.Provider value={{ settings: DEFAULT_SETTINGS } as unknown as React.ContextType<typeof SettingsCoreContext>}>
          <I18nProvider>
            <VaultCardsTab
              compact={false}
              cards={cardsCtrl}
              onClearSearch={() => {}}
              onCopySecret={async () => true}
            />
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
    expect(screen.getByText(/Verification required to reveal card details/i)).toBeTruthy();
    expect(screen.getByText('CVC: 999')).toBeTruthy();
    expect(screen.queryByText(/CVC \/ CVC/i)).toBeNull();
  });

  it('10. 2-step confirmations guard AiPhase4Card rag.clear, TabGroupContextMenu close, and ModsManagerCard remove', async () => {
    const baseApi = createPreviewFallbackAPI();
    const ragClear = vi.fn().mockResolvedValue({ ok: true });
    const apiRag: AetherAPI = {
      ...baseApi,
      rag: { reindex: vi.fn().mockResolvedValue({ ok: true, indexedCount: 0, skippedPrivateCount: 0 }), search: vi.fn().mockResolvedValue({ ok: true, results: [], indexedCount: 0 }), clear: ragClear },
    };
    const r1 = render(
      <ApiContext.Provider value={apiRag}>
        <SettingsCoreContext.Provider value={{ settings: { ...DEFAULT_SETTINGS, aiPosture: 'pilot' }, boosts: {} } as unknown as React.ContextType<typeof SettingsCoreContext>}>
          <I18nProvider>
            <ToastActionsContext.Provider value={{ showToast: () => {}, dismissToast: () => {} }}>
              <TabsCoreContext.Provider value={{ workspaces: DEFAULT_WORKSPACES, activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id } as unknown as React.ContextType<typeof TabsCoreContext>}>
                <AiPhase4Card compact={false} />
              </TabsCoreContext.Provider>
            </ToastActionsContext.Provider>
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
    fireEvent.click(screen.getByRole('button', { name: /Clear Index/i }));
    expect(ragClear).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: /Clear local RAG index\?/i }));
    await waitFor(() => expect(ragClear).toHaveBeenCalledTimes(1));
    r1.unmount();

    const group: TabGroup = {
      id: 'g1',
      name: 'Docs',
      color: 'cyan',
      collapsed: false,
      workspaceId: DEFAULT_WORKSPACES[0]!.id,
    };
    const closeMany = vi.fn().mockResolvedValue(undefined);
    const deleteGroup = vi.fn().mockResolvedValue(undefined);
    const r2 = render(
      <ApiContext.Provider
        value={{ ...baseApi, tabs: { ...baseApi.tabs, closeMany }, groups: { ...baseApi.groups, delete: deleteGroup } }}
      >
        <SettingsCoreContext.Provider value={{ settings: DEFAULT_SETTINGS } as unknown as React.ContextType<typeof SettingsCoreContext>}>
          <I18nProvider>
            <ToastActionsContext.Provider value={{ showToast: () => {}, dismissToast: () => {} }}>
              <TabsCoreContext.Provider
                value={{
                  tabs: [{ ...makeTab('t1', 'A', 'https://a.example'), groupId: 'g1' }],
                  workspaceTabs: [{ ...makeTab('t1', 'A', 'https://a.example'), groupId: 'g1' }],
                  tabGroups: [group],
                } as unknown as React.ContextType<typeof TabsCoreContext>}
              >
                <OverlayCoreContext.Provider
                  value={{ registerDismissHandler: () => () => {} } as unknown as React.ContextType<typeof OverlayCoreContext>}
                >
                  <TabGroupContextMenu state={{ group, x: 100, y: 100 }} onClose={() => {}} />
                </OverlayCoreContext.Provider>
              </TabsCoreContext.Provider>
            </ToastActionsContext.Provider>
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
    expect(screen.getByRole('dialog').getAttribute('aria-modal')).toBe('true');
    fireEvent.click(screen.getByRole('button', { name: /Close\s*\(\s*1\s*\)/i }));
    expect(closeMany).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: /^Close$/i }));
    await waitFor(() => expect(closeMany).toHaveBeenCalledWith(['t1']));
    r2.unmount();

    const onRemoveMod = vi.fn();
    render(
      <ApiContext.Provider value={baseApi}>
        <SettingsCoreContext.Provider value={{ settings: DEFAULT_SETTINGS } as unknown as React.ContextType<typeof SettingsCoreContext>}>
          <I18nProvider>
            <ModsManagerCard
          mods={[{ id: 'm1', name: 'Aurora', version: '1.0.0', enabled: true, tokens: {} }]}
          safeMode={false}
          modName=""
          modTokenKey=""
          modTokenValue=""
          onModNameChange={() => {}}
          onModTokenKeyChange={() => {}}
          onModTokenValueChange={() => {}}
          onToggleSafeMode={() => {}}
          onToggleMod={() => {}}
          onRemoveMod={onRemoveMod}
          onCreateMod={(e) => e.preventDefault()}
          t={(k) => k}
        />
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
    fireEvent.click(screen.getByRole('button', { name: /mods\.remove: Aurora/i }));
    expect(onRemoveMod).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: /mods\.removeConfirm Aurora/i }));
    expect(onRemoveMod).toHaveBeenCalledWith('m1');
  });

  it('11. BrowserMenuPopover uses grid-cols-4 language grid + PWA remove button and ThemePresetsCard renders light-polarity swatch colors', () => {
    const baseApi = createPreviewFallbackAPI();
    const removeApp = vi.fn().mockResolvedValue({ ok: true });
    const pwaItem: PwaManifestSummary = {
      appId: 'app-1',
      manifestUrl: 'https://mail.example.com/manifest.json',
      name: 'Mail App',
      shortName: 'Mail',
      startUrl: 'https://mail.example.com/',
      scope: 'https://mail.example.com/',
      display: 'standalone',
      windowControlsOverlay: false,
      themeColor: '#0ea5e9',
      workspaceId: 'ws-default',
      installedAt: Date.now(),
    };
    const r1 = render(
      <ApiContext.Provider
        value={{ ...baseApi, pwa: { ...baseApi.pwa!, launchApp: vi.fn().mockResolvedValue({ ok: true }), removeApp } }}
      >
        <SettingsCoreContext.Provider value={{ settings: DEFAULT_SETTINGS, boosts: {} } as unknown as React.ContextType<typeof SettingsCoreContext>}>
          <I18nProvider>
            <ToastActionsContext.Provider value={{ showToast: () => {}, dismissToast: () => {} }}>
              <TabsCoreContext.Provider
                value={{
                  tabs: [makeTab('t1', 'Mail', 'https://mail.example.com/')],
                  activeTabId: 't1',
                  activeTab: makeTab('t1', 'Mail', 'https://mail.example.com/'),
                  workspaces: DEFAULT_WORKSPACES,
                  activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
                  openInternalPage: async () => {},
                } as unknown as React.ContextType<typeof TabsCoreContext>}
              >
                <TunnelContext.Provider value={{ tunnelStatus: { mode: 'off', state: 'off' } } as unknown as React.ContextType<typeof TunnelContext>}>
                  <PwaAppsContext.Provider value={[pwaItem]}>
                    <OverlayCoreContext.Provider
                      value={{
                        activePopover: 'menu',
                        setActivePopover: () => {},
                        closeAllOverlays: () => {},
                        zenMode: false,
                        setZenMode: () => {},
                        setClearDataModalOpen: () => {},
                        setVisualSwitcherOpen: () => {},
                      } as unknown as React.ContextType<typeof OverlayCoreContext>}
                    >
                      <BrowserMenuPopover />
                    </OverlayCoreContext.Provider>
                  </PwaAppsContext.Provider>
                </TunnelContext.Provider>
              </TabsCoreContext.Provider>
            </ToastActionsContext.Provider>
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
    // Quick language switcher grid should be symmetric 4-column when expanded
    const langBtn = document.querySelector('.grid-cols-4');
    // Note: language grid lives inside the expandable "More tools" disclosure; check class exists after opening or directly on popover markup
    if (!langBtn) {
      const moreBtn = screen.getByRole('button', { name: /^More Tools$/i });
      fireEvent.click(moreBtn);
    }
    expect(document.querySelector('.grid-cols-4')).toBeTruthy();
    expect(document.querySelector('.grid-cols-5')).toBeNull();
    // Check PWA remove button exists
    const removePwaBtn = screen.getByRole('button', { name: /Remove App|Remove|Uninstall/i });
    expect(removePwaBtn).toBeTruthy();
    fireEvent.click(removePwaBtn);
    expect(removeApp).not.toHaveBeenCalled();

    r1.unmount();

    render(
      <ApiContext.Provider value={baseApi}>
        <SettingsCoreContext.Provider value={{ settings: DEFAULT_SETTINGS } as unknown as React.ContextType<typeof SettingsCoreContext>}>
          <I18nProvider>
            <ThemePresetsCard
          compact={false}
          settings={{ ...DEFAULT_SETTINGS, theme: 'light' }}
          displayedTheme="light"
          darkPolarity={false}
          effectivePreviewAccentId="indigo"
          effectivePreviewCustomHex=""
          ecoReduced={false}
          highContrast={false}
          wsThemeOverride={undefined}
          activeWsDisplayName="Default"
          globalAccent={{ id: 'indigo', hex: '#4f46e5', isCustom: false }}
          hexInput="#4f46e5"
          hexError=""
          getPolarityLabel={(p) => p}
          onUpdateSetting={() => {}}
          onSelectPresetAccent={() => {}}
          onApplyCustomHex={() => {}}
          onHexInputChange={() => {}}
          onHexErrorChange={() => {}}
          t={(k) => k}
        />
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );
    const indigoSwatch = screen.getByRole('button', { name: /indigo/i }).querySelector('span')!;
    expect(indigoSwatch.style.backgroundColor).toBeTruthy();
    const expectedLight = themeUtils.resolveActiveAccent('indigo', undefined, false).hex;
    expect(indigoSwatch.getAttribute('style') ?? '').toMatch(
      new RegExp(expectedLight.replace('#', '#?') + '|rgb\\(', 'i')
    );
  });
});
