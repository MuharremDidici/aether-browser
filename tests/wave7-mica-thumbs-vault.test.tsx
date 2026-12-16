// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React, { useState } from 'react';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type { BrowserSettings, SystemMetrics, Tab } from '@shared/types';
import type {
  TunnelConfig,
  TunnelStatus,
  VaultAddress,
  VaultCard,
  VaultCardSummary,
  VaultStatus,
} from '@shared/security-types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  MetricsContext,
  OverlayCoreContext,
  PermissionPromptContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
  ToastListContext,
  TunnelContext,
  VaultAutofillContext,
} from '../src/renderer/src/store/contexts';
import type {
  OverlayCoreContextValue,
  TabsCoreContextValue,
  TunnelContextValue,
  VaultAutofillContextValue,
} from '../src/renderer/src/store/types';
import { applyMicaBackdrop, applyThemeToDocument } from '../src/renderer/src/utils/theme';
import { TabHoverCard } from '../src/renderer/src/components/TabHoverCard';
import { VisualTabSwitcher } from '../src/renderer/src/components/VisualTabSwitcher';
import { VaultPage } from '../src/renderer/src/components/pages/VaultPage';
import { PerformancePage } from '../src/renderer/src/components/pages/PerformancePage';
import { TunnelPopover } from '../src/renderer/src/components/popovers/TunnelPopover';
import { ThemeAppearanceSection } from '../src/renderer/src/components/settings/ThemeAppearanceSection';
import { PrivacySecuritySection } from '../src/renderer/src/components/settings/PrivacySecuritySection';

const REPO_ROOT = path.resolve(__dirname, '..');

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com',
    title: 'Example Page',
    favicon: '',
    isLoading: false,
    canGoBack: true,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 64_000,
    cpuPercent: 1.5,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 0,
    ...overrides,
  };
}

function makeOverlayCore(
  overrides: Partial<OverlayCoreContextValue> = {}
): OverlayCoreContextValue {
  return {
    sidebarPanel: 'none',
    setSidebarPanel: vi.fn(),
    toggleSidebarPanel: vi.fn(),
    verticalTabsCollapsed: false,
    setVerticalTabsCollapsed: vi.fn(),
    glassDrawerOpen: false,
    setGlassDrawerOpen: vi.fn(),
    activePopover: 'none',
    setActivePopover: vi.fn(),
    focusOmnibox: vi.fn(),
    commandPaletteOpen: false,
    setCommandPaletteOpen: vi.fn(),
    findBarOpen: false,
    setFindBarOpen: vi.fn(),
    clearDataModalOpen: false,
    setClearDataModalOpen: vi.fn(),
    zenMode: false,
    setZenMode: vi.fn(),
    visualSwitcherOpen: false,
    setVisualSwitcherOpen: vi.fn(),
    qrModalOpen: false,
    setQrModalOpen: vi.fn(),
    regionCaptureOpen: false,
    setRegionCaptureOpen: vi.fn(),
    readerContent: null,
    setReaderContent: vi.fn(),
    tabContextMenu: null,
    setTabContextMenu: vi.fn(),
    hasOverlay: false,
    closeAllOverlays: vi.fn(),
    registerDismissHandler: () => () => {},
    ...overrides,
  };
}

function makeTabsCore(
  tabs: Tab[] = [makeTab()],
  overrides: Partial<TabsCoreContextValue> = {}
): TabsCoreContextValue {
  return {
    ready: true,
    tabs,
    workspaceTabs: tabs,
    activeTabId: tabs[0]?.id ?? null,
    activeTab: tabs[0] ?? null,
    tabGroups: [],
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
    activeWorkspace: DEFAULT_WORKSPACES[0]!,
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
    ...overrides,
  };
}

function makeRect(left = 20, top = 20, width = 160, height = 34): DOMRect {
  return {
    x: left,
    y: top,
    left,
    top,
    width,
    height,
    right: left + width,
    bottom: top + height,
    toJSON: () => ({}),
  } as DOMRect;
}

function Wrapper({
  api,
  settingsOverride,
  tabs,
  tabsOverride,
  overlayOverride,
  metrics = null,
  tunnelStatus = DEFAULT_TUNNEL_STATUS,
  tunnelConfig = DEFAULT_TUNNEL_CONFIG,
  updateTunnelConfig = vi.fn(async () => tunnelStatus),
  vaultAutofill,
  children,
}: {
  api?: AetherAPI;
  settingsOverride?: Partial<BrowserSettings>;
  tabs?: Tab[];
  tabsOverride?: Partial<TabsCoreContextValue>;
  overlayOverride?: Partial<OverlayCoreContextValue>;
  metrics?: SystemMetrics | null;
  tunnelStatus?: TunnelStatus;
  tunnelConfig?: TunnelConfig;
  updateTunnelConfig?: (patch: Partial<TunnelConfig>) => Promise<TunnelStatus | null>;
  vaultAutofill?: Partial<VaultAutofillContextValue>;
  children: React.ReactNode;
}) {
  const effectiveApi = api ?? createPreviewFallbackAPI();
  const [settings] = useState<BrowserSettings>({
    ...DEFAULT_SETTINGS,
    language: 'en',
    ...settingsOverride,
  });

  const tunnelCtx: TunnelContextValue = {
    tunnelStatus,
    tunnelConfig,
    tunnelTesting: false,
    lastTestResult: null,
    setTunnelMode: vi.fn(async () => tunnelStatus),
    quickToggleTunnel: vi.fn(async () => tunnelStatus),
    updateTunnelConfig,
    newTorCircuit: vi.fn(async () => true),
    testTunnelConnection: vi.fn(async () => null),
  };

  const vaultCtx: VaultAutofillContextValue = {
    vaultCards: [],
    vaultAddresses: [],
    inlineAutofillPrompt: null,
    refreshVaultCardsAndAddresses: vi.fn(async () => {}),
    getVaultCard: vi.fn(async () => null),
    saveVaultCard: vi.fn(async () => null),
    deleteVaultCard: vi.fn(async () => true),
    saveVaultAddress: vi.fn(async () => null),
    deleteVaultAddress: vi.fn(async () => true),
    triggerInlineAutofill: vi.fn(async () => ({ ok: true })),
    dismissInlineAutofillPrompt: vi.fn(),
    ...vaultAutofill,
  };

  return (
    <ApiContext.Provider value={effectiveApi}>
      <SettingsCoreContext.Provider
        value={{
          settings,
          accentId: 'indigo',
          setAccentId: vi.fn(),
          customAccentHex: '',
          setCustomAccentHex: vi.fn(),
          hydrated: true,
        }}
      >
        <TabsCoreContext.Provider value={makeTabsCore(tabs, tabsOverride)}>
          <OverlayCoreContext.Provider value={makeOverlayCore(overlayOverride)}>
            <MetricsContext.Provider value={{ metrics }}>
              <TunnelContext.Provider value={tunnelCtx}>
                <PermissionPromptContext.Provider
                  value={{
                    currentPrompt: null,
                    pendingCount: 0,
                    respondPermissionPrompt: vi.fn(async () => {}),
                    dismissPermissionPrompt: vi.fn(),
                    toggleForgetfulDomain: vi.fn(async (domain) => ({
                      domain,
                      enabled: true,
                      forgetfulDomains: [domain],
                    })),
                  }}
                >
                  <VaultAutofillContext.Provider value={vaultCtx}>
                    <ToastListContext.Provider value={{ toasts: [] }}>
                      <ToastActionsContext.Provider
                        value={{ showToast: vi.fn(), dismissToast: vi.fn() }}
                      >
                        <I18nProvider>{children}</I18nProvider>
                      </ToastActionsContext.Provider>
                    </ToastListContext.Provider>
                  </VaultAutofillContext.Provider>
                </PermissionPromptContext.Provider>
              </TunnelContext.Provider>
            </MetricsContext.Provider>
          </OverlayCoreContext.Provider>
        </TabsCoreContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('Wave 7B Part 2: Mica, Live Thumbnails, Vault Cards/Addresses, GPU Telemetry, Tor Bridges & Settings', () => {
  beforeEach(async () => {
    resetLocaleCache();
    resetAetherAPICache();
    await loadLocale('en');
    document.documentElement.className = '';
    document.documentElement.removeAttribute('data-mica-backdrop');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    resetAetherAPICache();
    resetLocaleCache();
    document.documentElement.className = '';
    document.documentElement.removeAttribute('data-mica-backdrop');
  });

  it('1. Hardware Mica Backdrop: toggles html.aether-mica via theme helpers and enforces zero-blur CSS audit', () => {
    applyMicaBackdrop(true);
    expect(document.documentElement.classList.contains('aether-mica')).toBe(true);
    expect(document.documentElement.getAttribute('data-mica-backdrop')).toBe('true');

    // Omitting 8th arg preserves existing Mica state
    applyThemeToDocument('dark', 'indigo', false);
    expect(document.documentElement.classList.contains('aether-mica')).toBe(true);

    // Explicit false disables Mica
    applyThemeToDocument('dark', 'indigo', false, undefined, false, undefined, undefined, false);
    expect(document.documentElement.classList.contains('aether-mica')).toBe(false);
    expect(document.documentElement.hasAttribute('data-mica-backdrop')).toBe(false);

    // Explicit true enables Mica
    applyThemeToDocument('light', 'cyan', false, undefined, false, undefined, undefined, true);
    expect(document.documentElement.classList.contains('aether-mica')).toBe(true);

    const css = fs.readFileSync(path.join(REPO_ROOT, 'src/renderer/src/index.css'), 'utf8');
    const cssNoComments = css.replace(/\/\*[\s\S]*?\*\//g, '');
    expect(cssNoComments).toContain('html.aether-mica');
    expect(cssNoComments).toContain('background-color: transparent');
    expect(cssNoComments).not.toMatch(/backdrop-filter:\s*blur/i);
    expect(cssNoComments).not.toMatch(/\btransition-all\b/);
    expect(cssNoComments).not.toMatch(/\btransition-\[(?:max-)?width\]/);
  });

  it('2. Live Tab Thumbnails: TabHoverCard renders thumbnailUrl and falls back gracefully on image error', () => {
    const thumbData = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJ';
    const { rerender } = render(
      <Wrapper>
        <TabHoverCard
          tab={makeTab({
            title: 'Rust Docs',
            url: 'https://doc.rust-lang.org',
            thumbnailUrl: thumbData,
          })}
          anchorRect={makeRect()}
          orientation="horizontal"
          isInSplit={false}
        />
      </Wrapper>
    );

    const img = document.querySelector('img[src="' + thumbData + '"]') as HTMLImageElement | null;
    expect(img).not.toBeNull();
    expect(img?.alt).toBe('Rust Docs');

    // Image error falls back cleanly without breaking card title/host
    fireEvent.error(img!);
    expect(document.querySelector('img[src="' + thumbData + '"]')).toBeNull();
    expect(screen.getByText('Rust Docs')).toBeTruthy();
    expect(screen.getByText('doc.rust-lang.org')).toBeTruthy();

    // Also supports aether-chrome://localhost/thumb/<id>
    const cacheThumb = 'aether-chrome://localhost/thumb/tab-1';
    rerender(
      <Wrapper>
        <TabHoverCard
          tab={makeTab({
            title: 'Rust Docs',
            url: 'https://doc.rust-lang.org',
            thumbnailUrl: cacheThumb,
          })}
          anchorRect={makeRect()}
          orientation="horizontal"
          isInSplit={false}
        />
      </Wrapper>
    );
    expect(document.querySelector('img[src="' + cacheThumb + '"]')).not.toBeNull();
  });

  it('3. Live Tab Thumbnails: VisualTabSwitcher renders thumbnailUrl and falls back cleanly on error', () => {
    const thumbUrl = 'aether-chrome://localhost/thumb/tab-thumb-2';
    const tabs = [
      makeTab({ id: 'tab-thumb-2', title: 'MDN Web Docs', url: 'https://developer.mozilla.org', thumbnailUrl: thumbUrl }),
      makeTab({ id: 'tab-no-thumb', title: 'No Thumb Tab', url: 'https://example.org' }),
    ];

    render(
      <Wrapper tabs={tabs} overlayOverride={{ visualSwitcherOpen: true }}>
        <VisualTabSwitcher />
      </Wrapper>
    );

    const thumbImg = document.querySelector('img[src="' + thumbUrl + '"]') as HTMLImageElement | null;
    expect(thumbImg).not.toBeNull();
    expect(thumbImg?.alt).toBe('MDN Web Docs');

    fireEvent.error(thumbImg!);
    expect(document.querySelector('img[src="' + thumbUrl + '"]')).toBeNull();
    expect(screen.getByText('MDN Web Docs')).toBeTruthy();
    expect(screen.getByText('No Thumb Tab')).toBeTruthy();
  });

  it('4. VaultPage Cards & Addresses tabs: respects locked state, reveals cards, and saves/deletes cards and addresses', async () => {
    const api = createPreviewFallbackAPI();
    const unlockedStatus: VaultStatus = {
      initialized: true,
      unlocked: true,
      entryCount: 0,
      usesSafeStorage: true,
      autoLockMinutes: 15,
      failedAttempts: 0,
      lockedUntil: null,
    };
    vi.spyOn(api.vault, 'getStatus').mockResolvedValue(unlockedStatus);
    vi.spyOn(api.vault, 'list').mockResolvedValue([]);
    vi.spyOn(api.vault, 'getHealth').mockResolvedValue({
      score: 100,
      totalEntries: 0,
      weakCount: 0,
      shortCount: 0,
      reusedCount: 0,
      oldCount: 0,
      missingTotpCount: 0,
      weakIds: [],
      reusedIds: [],
      oldIds: [],
    });

    const cards: VaultCardSummary[] = [
      {
        id: 'card-1',
        label: 'Personal Visa',
        cardholderName: 'Ada Lovelace',
        brand: 'Visa',
        last4: '4242',
        expMonth: 8,
        expYear: 2028,
        createdAt: 1000,
        updatedAt: 1000,
      },
    ];
    const fullCard: VaultCard = {
      ...cards[0]!,
      cardNumber: '4111222233334242',
      cvc: '789',
    };
    const addresses: VaultAddress[] = [
      {
        id: 'addr-1',
        label: 'Home',
        fullName: 'Ada Lovelace',
        email: 'ada@example.com',
        phone: '+1 555 0100',
        line1: '10 Analytical Engine Way',
        line2: 'Suite 2',
        city: 'London',
        state: 'LDN',
        postalCode: 'SW1A 1AA',
        country: 'UK',
        createdAt: 1000,
        updatedAt: 1000,
      },
    ];

    const getVaultCard = vi.fn(async () => fullCard);
    const saveVaultCard = vi.fn(async (input) => ({
      id: input.id ?? 'card-2',
      label: input.label,
      cardholderName: input.cardholderName,
      brand: 'Mastercard',
      last4: input.cardNumber.slice(-4),
      expMonth: input.expMonth,
      expYear: input.expYear,
      createdAt: 2000,
      updatedAt: 2000,
    }));
    const deleteVaultCard = vi.fn(async () => true);
    const saveVaultAddress = vi.fn(async (input) => ({
      ...input,
      id: input.id ?? 'addr-2',
      createdAt: 2000,
      updatedAt: 2000,
    }));
    const deleteVaultAddress = vi.fn(async () => true);

    render(
      <Wrapper
        api={api}
        vaultAutofill={{
          vaultCards: cards,
          vaultAddresses: addresses,
          getVaultCard,
          saveVaultCard,
          deleteVaultCard,
          saveVaultAddress,
          deleteVaultAddress,
        }}
      >
        <VaultPage />
      </Wrapper>
    );

    // Switch to Cards tab
    const cardsTab = await screen.findByRole('button', {
      name: new RegExp(translateCached('en', 'vault.tabCards')),
    });
    fireEvent.click(cardsTab);

    expect(screen.getByText('Personal Visa')).toBeTruthy();
    expect(screen.getByText('•••• 4242')).toBeTruthy();
    expect(screen.getByText('08/2028')).toBeTruthy();

    // 1-click reveal fetches full card via getVaultCard
    fireEvent.click(
      screen.getByRole('button', {
        name: `${translateCached('en', 'vault.showPassword')}: Personal Visa`,
      })
    );
    await waitFor(() => {
      expect(getVaultCard).toHaveBeenCalledWith('card-1');
      expect(screen.getByText('4111 2222 3333 4242')).toBeTruthy();
      expect(screen.getByText('CVC: 789')).toBeTruthy();
    });

    // Delete card with confirmation
    fireEvent.click(
      screen.getByRole('button', {
        name: `${translateCached('en', 'common.delete')} Personal Visa`,
      })
    );
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.confirmDelete') }));
    await waitFor(() => {
      expect(deleteVaultCard).toHaveBeenCalledWith('card-1');
    });

    // Add new card
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.newCard') }));
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.cardLabel')), {
      target: { value: 'Work Card' },
    });
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.cardholderName')), {
      target: { value: 'Ada Lovelace' },
    });
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.cardNumber')), {
      target: { value: '5500000000001234' },
    });
    fireEvent.change(screen.getByLabelText('MM'), { target: { value: '12' } });
    fireEvent.change(screen.getByLabelText('YYYY'), { target: { value: '2030' } });
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.cardCvc')), {
      target: { value: '456' },
    });
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.saveEncrypted') }));
    await waitFor(() => {
      expect(saveVaultCard).toHaveBeenCalledWith(
        expect.objectContaining({
          label: 'Work Card',
          cardNumber: '5500000000001234',
          expMonth: 12,
          expYear: 2030,
          cvc: '456',
        })
      );
    });

    // Switch to Addresses tab
    fireEvent.click(
      screen.getByRole('button', {
        name: new RegExp(translateCached('en', 'vault.tabAddresses')),
      })
    );
    expect(screen.getByText('Home')).toBeTruthy();
    expect(screen.getByText('10 Analytical Engine Way')).toBeTruthy();

    // Add new address
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.newAddress') }));
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.addressLabel')), {
      target: { value: 'Office' },
    });
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.addressFullName')), {
      target: { value: 'Grace Hopper' },
    });
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.addressLine1')), {
      target: { value: '1 Compiler Blvd' },
    });
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.saveEncrypted') }));
    await waitFor(() => {
      expect(saveVaultAddress).toHaveBeenCalledWith(
        expect.objectContaining({
          label: 'Office',
          fullName: 'Grace Hopper',
          line1: '1 Compiler Blvd',
        })
      );
    });

    // Delete address with confirmation
    fireEvent.click(
      screen.getByRole('button', {
        name: `${translateCached('en', 'common.delete')} Home`,
      })
    );
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.confirmDelete') }));
    await waitFor(() => {
      expect(deleteVaultAddress).toHaveBeenCalledWith('addr-1');
    });

    // Locked vault state must not show Cards/Addresses tabs
    cleanup();
    const lockedApi = createPreviewFallbackAPI();
    vi.spyOn(lockedApi.vault, 'getStatus').mockResolvedValue({
      ...unlockedStatus,
      unlocked: false,
    });
    render(
      <Wrapper
        api={lockedApi}
        vaultAutofill={{ vaultCards: cards, vaultAddresses: addresses }}
      >
        <VaultPage />
      </Wrapper>
    );
    await screen.findByText(translateCached('en', 'vault.unlockTitle'));
    expect(screen.queryByText('Personal Visa')).toBeNull();
    expect(screen.queryByText('10 Analytical Engine Way')).toBeNull();
  });

  it('5. PerformancePage displays DXGI Dedicated VRAM, PDH GPU Engine %, GPU Adapter Name, and GPU-process CPU %', () => {
    const metrics: SystemMetrics = {
      timestamp: Date.now(),
      totalCpuPercent: 18.4,
      totalMemoryMB: 2048,
      gpuMemoryMB: 256,
      gpuCpuPercent: 4.2,
      gpuProcessCpuPercent: 4.2,
      gpuVramMB: 8192,
      gpuUsagePct: 34.5,
      gpuAdapterName: 'NVIDIA GeForce RTX 4070',
      activeTabCount: 3,
      hibernatedTabCount: 1,
      estimatedMemorySavedMB: 320,
      estimatedCpuSavedPercent: 12,
      ecoMode: 'eco',
      processes: [],
    };

    const { rerender } = render(
      <Wrapper metrics={metrics}>
        <PerformancePage />
      </Wrapper>
    );

    expect(screen.getByText('NVIDIA GeForce RTX 4070')).toBeTruthy();
    expect(screen.getByText('8.00 GB')).toBeTruthy();
    expect(screen.getByText('34.5%')).toBeTruthy();
    expect(screen.getByText('4.2%')).toBeTruthy();

    // Fallback when DXGI/PDH metrics are absent
    rerender(
      <Wrapper
        metrics={{
          ...metrics,
          gpuVramMB: undefined,
          gpuUsagePct: undefined,
          gpuAdapterName: undefined,
        }}
      >
        <PerformancePage />
      </Wrapper>
    );
    expect(screen.getByText(translateCached('en', 'perf.gpuUnknownAdapter'))).toBeTruthy();
    expect(screen.getByText('256 MB')).toBeTruthy();
  });

  it('6. TunnelPopover shows HTTP/3 QUIC Direct badge, .onion status, bridges editor, and Ephemeral Private Tor toggle', async () => {
    const updateTunnelConfig = vi.fn(async (patch: Partial<TunnelConfig>) => ({
      ...DEFAULT_TUNNEL_STATUS,
      mode: 'tor' as const,
      state: 'connected' as const,
      ...patch,
    }));

    const { rerender } = render(
      <Wrapper
        overlayOverride={{ activePopover: 'tunnel' }}
        tunnelStatus={{
          ...DEFAULT_TUNNEL_STATUS,
          mode: 'off',
          state: 'off',
          quicDirect: true,
          onionSupported: false,
        }}
        updateTunnelConfig={updateTunnelConfig}
      >
        <TunnelPopover />
      </Wrapper>
    );

    expect(screen.getByText(translateCached('en', 'tunnel.quicDirectBadge'))).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'tunnel.onionActiveHint'))).toBeTruthy();

    // Switch to Tor mode with onionSupported=true
    rerender(
      <Wrapper
        overlayOverride={{ activePopover: 'tunnel' }}
        tunnelStatus={{
          ...DEFAULT_TUNNEL_STATUS,
          mode: 'tor',
          state: 'connected',
          onionSupported: true,
          quicDirect: false,
          torEphemeralPrivate: false,
        }}
        tunnelConfig={{
          ...DEFAULT_TUNNEL_CONFIG,
          mode: 'tor',
          torBridges: ['obfs4 192.0.2.1:443'],
          torEphemeralPrivate: false,
        }}
        updateTunnelConfig={updateTunnelConfig}
      >
        <TunnelPopover />
      </Wrapper>
    );

    expect(screen.getByText(translateCached('en', 'tunnel.onionSupportedBadge'))).toBeTruthy();

    // Ephemeral Private Tor toggle
    const ephemeralToggle = screen.getByRole('switch', {
      name: translateCached('en', 'tunnel.torEphemeralPrivate'),
    });
    fireEvent.click(ephemeralToggle);
    await waitFor(() => {
      expect(updateTunnelConfig).toHaveBeenCalledWith({ torEphemeralPrivate: true });
    });

    // Pluggable bridges editor + Save button
    const bridgesInput = screen.getByLabelText(
      translateCached('en', 'tunnel.torBridgesLabel')
    ) as HTMLTextAreaElement;
    expect(bridgesInput.value).toBe('obfs4 192.0.2.1:443');
    fireEvent.change(bridgesInput, {
      target: { value: 'obfs4 192.0.2.1:443\nsnowflake 192.0.2.2:80' },
    });
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.save') }));
    await waitFor(() => {
      expect(updateTunnelConfig).toHaveBeenCalledWith({
        torBridges: ['obfs4 192.0.2.1:443', 'snowflake 192.0.2.2:80'],
      });
    });
  });

  it('7. Settings sections: ThemeAppearanceSection Mica & Shell Engine controls + PrivacySecuritySection Extensions controls', async () => {
    const api = createPreviewFallbackAPI();
    const updateSpy = vi.spyOn(api.settings, 'update').mockResolvedValue({
      ...DEFAULT_SETTINGS,
      micaBackdrop: true,
      shellEngine: 'native-d2d',
      extensionsEnabled: false,
    });
    const openInternalPage = vi.fn(async () => {});

    render(
      <Wrapper
        api={api}
        tabsOverride={{ openInternalPage }}
        settingsOverride={{
          micaBackdrop: false,
          shellEngine: 'aura-webview',
          extensionsEnabled: true,
        }}
      >
        <ThemeAppearanceSection
          ntpWidgets={DEFAULT_SETTINGS.ntpWidgets}
          onUpdateNtpWidgets={vi.fn(async () => {})}
        />
        <PrivacySecuritySection />
      </Wrapper>
    );

    // Mica toggle
    fireEvent.click(
      screen.getByRole('switch', { name: translateCached('en', 'settings.micaBackdrop') })
    );
    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith({ micaBackdrop: true });
      expect(document.documentElement.classList.contains('aether-mica')).toBe(true);
    });

    // Shell Engine selector + restart hint
    expect(screen.getByText(translateCached('en', 'settings.restartRequired'))).toBeTruthy();
    const shellSelect = screen.getByLabelText(
      translateCached('en', 'settings.shellEngine')
    ) as HTMLSelectElement;
    fireEvent.change(shellSelect, { target: { value: 'native-d2d' } });
    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith({ shellEngine: 'native-d2d' });
    });

    // Extensions toggle + open aether://extensions button
    fireEvent.click(
      screen.getByRole('switch', { name: translateCached('en', 'extensions.globalToggle') })
    );
    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith({ extensionsEnabled: false });
    });

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'extensions.title') }));
    expect(openInternalPage).toHaveBeenCalledWith('extensions');
  });
});
