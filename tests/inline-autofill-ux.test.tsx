// @vitest-environment happy-dom
import React, { act } from 'react';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type {
  InlineAutofillRequest,
  InlineAutofillResult,
  VaultAddress,
  VaultCardSummary,
  VaultEntrySummary,
} from '@shared/security-types';
import type { Tab, Workspace } from '@shared/types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
  VaultAutofillContext,
} from '../src/renderer/src/store/contexts';
import type {
  SettingsCoreContextValue,
  TabsCoreContextValue,
  VaultAutofillContextValue,
} from '../src/renderer/src/store/types';
import { InlineAutofillBanner } from '../src/renderer/src/components/shell/InlineAutofillBanner';
import { computeInlineAnchorStyle } from '../src/renderer/src/components/shell/inline-autofill/anchorPosition';
import { cancelClipboardAutoClear } from '../src/renderer/src/utils/clipboard';

const makeWorkspace = (overrides: Partial<Workspace> = {}): Workspace => ({
  id: 'ws-1',
  name: 'Work',
  icon: 'briefcase',
  color: 'indigo',
  partition: 'persist:ws-1',
  isPrivate: false,
  strictIsolation: false,
  ...overrides,
});

const makeTab = (overrides: Partial<Tab> = {}): Tab => ({
  id: 'tab-1',
  url: 'https://login.example.com/signin',
  title: 'Sign In',
  favicon: '',
  isLoading: false,
  canGoBack: false,
  canGoForward: false,
  isPinned: false,
  isMuted: false,
  isAudible: false,
  isHibernated: false,
  groupId: null,
  workspaceId: DEFAULT_WORKSPACES[0]!.id,
  memoryKB: 24_000,
  cpuPercent: 0.2,
  lastActiveAt: 1_000,
  isPrivate: false,
  zoomFactor: 1,
  ...overrides,
});

const makeEntry = (overrides: Partial<VaultEntrySummary> = {}): VaultEntrySummary => ({
  id: 'entry-1',
  title: 'Example Login',
  origin: 'https://login.example.com',
  username: 'alice@example.com',
  createdAt: 1_000,
  updatedAt: 1_000,
  ...overrides,
});

const makeCard = (overrides: Partial<VaultCardSummary> = {}): VaultCardSummary => ({
  id: 'card-1',
  label: 'Personal Visa',
  cardholderName: 'Alice Example',
  brand: 'Visa',
  last4: '4242',
  expMonth: 12,
  expYear: 2029,
  createdAt: 1_000,
  updatedAt: 1_000,
  ...overrides,
});

const makeAddress = (overrides: Partial<VaultAddress> = {}): VaultAddress => ({
  id: 'addr-1',
  label: 'Home',
  fullName: 'Alice Example',
  email: 'alice@example.com',
  phone: '555-0100',
  line1: '123 Main St',
  line2: '',
  city: 'Metropolis',
  state: 'CA',
  postalCode: '94016',
  country: 'US',
  createdAt: 1_000,
  updatedAt: 1_000,
  ...overrides,
});

interface RenderOpts {
  api?: AetherAPI;
  prompt: InlineAutofillRequest | null;
  vaultCards?: VaultCardSummary[];
  vaultAddresses?: VaultAddress[];
  openInternalPage?: (page: string) => Promise<void>;
  triggerInlineAutofill?: (params: {
    tabId?: string;
    kind: InlineAutofillRequest['kind'];
    itemId?: string;
  }) => Promise<InlineAutofillResult>;
  dismissInlineAutofillPrompt?: () => void;
  showToast?: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  isFullScreen?: boolean;
}

function renderBanner(opts: RenderOpts) {
  const api = opts.api ?? createPreviewFallbackAPI();
  const openInternalPage = opts.openInternalPage ?? vi.fn(async () => {});
  const triggerInlineAutofill =
    opts.triggerInlineAutofill ?? vi.fn(async (): Promise<InlineAutofillResult> => ({ ok: true }));
  const dismissInlineAutofillPrompt = opts.dismissInlineAutofillPrompt ?? vi.fn();
  const showToast = opts.showToast ?? vi.fn();

  const ws = makeWorkspace();
  const tab = makeTab({ workspaceId: ws.id });
  const tabsCore: TabsCoreContextValue = {
    ready: true,
    tabs: [tab],
    workspaceTabs: [tab],
    activeTabId: tab.id,
    activeTab: tab,
    tabGroups: [],
    workspaces: [ws],
    activeWorkspaceId: ws.id,
    activeWorkspace: ws,
    splitView: {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: 0.5,
      layout: 'cols-2',
    },
    uncleanShutdown: false,
    dismissCrashBanner: () => {},
    openInternalPage,
    toggleReaderMode: async () => {},
    closeTabsToRight: async () => 0,
  };

  const vaultAutofill: VaultAutofillContextValue = {
    vaultCards: opts.vaultCards ?? [],
    vaultAddresses: opts.vaultAddresses ?? [],
    inlineAutofillPrompt: opts.prompt,
    refreshVaultCardsAndAddresses: async () => {},
    getVaultCard: async () => null,
    saveVaultCard: async () => null,
    deleteVaultCard: async () => false,
    saveVaultAddress: async () => null,
    deleteVaultAddress: async () => false,
    triggerInlineAutofill,
    dismissInlineAutofillPrompt,
  };

  const settingsCore: SettingsCoreContextValue = {
    settings: { ...DEFAULT_SETTINGS, language: 'en' },
    accentId: 'indigo',
    setAccentId: () => {},
    customAccentHex: '',
    setCustomAccentHex: () => {},
    hydrated: true,
  };

  const view = render(
    <React.Fragment>
      <ApiContext.Provider value={api}>
        <TabsCoreContext.Provider value={tabsCore}>
          <VaultAutofillContext.Provider value={vaultAutofill}>
            <ToastActionsContext.Provider value={{ showToast, dismissToast: () => {} }}>
              <SettingsCoreContext.Provider value={settingsCore}>
                <I18nProvider>
                  <InlineAutofillBanner isFullScreen={opts.isFullScreen ?? false} />
                </I18nProvider>
              </SettingsCoreContext.Provider>
            </ToastActionsContext.Provider>
          </VaultAutofillContext.Provider>
        </TabsCoreContext.Provider>
      </ApiContext.Provider>
    </React.Fragment>
  );

  return {
    ...view,
    api,
    openInternalPage,
    triggerInlineAutofill,
    dismissInlineAutofillPrompt,
    showToast,
  };
}

describe('InlineAutofillBanner hybrid unlock & anchoring UX', () => {
  const origInnerWidth = window.innerWidth;
  const origInnerHeight = window.innerHeight;
  const origClipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');

  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1280 });
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 720 });
    document.documentElement.dir = 'ltr';
  });

  afterEach(() => {
    cancelClipboardAutoClear();
    cleanup();
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: origInnerWidth });
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: origInnerHeight });
    if (origClipboard) {
      Object.defineProperty(navigator, 'clipboard', origClipboard);
    }
    vi.restoreAllMocks();
  });

  it('1. Locked vault without Hello renders inline master password, never opens vault tab, unlocks and auto-fills single login', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.vault, 'helloStatus').mockResolvedValue({
      available: false,
      enabled: false,
      unavailableReason: 'not-configured',
    });
    const unlockSpy = vi.spyOn(api.vault, 'unlock').mockResolvedValue(true);
    const autofillStateSpy = vi.spyOn(api.vault, 'getAutofillState').mockResolvedValue({
      tabId: 'tab-1',
      origin: 'https://login.example.com',
      hasForm: true,
      locked: false,
      initialized: true,
      entries: [makeEntry({ id: 'e-single', username: 'solo@example.com' })],
    });
    const openInternalPage = vi.fn(async () => {});
    const triggerInlineAutofill = vi.fn(async (): Promise<InlineAutofillResult> => ({ ok: true }));
    const showToast = vi.fn();

    await act(async () => {
      renderBanner({
        api,
        prompt: {
          tabId: 'tab-1',
          origin: 'https://login.example.com',
          kind: 'password',
          locked: true,
          initialized: true,
          anchorRect: { x: 240, top: 180, y: 216, width: 280, height: 36 },
        },
        openInternalPage,
        triggerInlineAutofill,
        showToast,
      });
      await Promise.resolve();
    });

    expect(openInternalPage).not.toHaveBeenCalled();
    expect(screen.getByText(translateCached('en', 'vault.inlineLocked'))).toBeTruthy();

    const pwInput = screen.getByLabelText(translateCached('en', 'vault.masterPlaceholder'));
    await act(async () => {
      fireEvent.change(pwInput, { target: { value: 'StrongMaster#2026' } });
      fireEvent.submit(pwInput.closest('form')!);
    });

    await waitFor(() => {
      expect(unlockSpy).toHaveBeenCalledWith('StrongMaster#2026');
      expect(autofillStateSpy).toHaveBeenCalledWith('tab-1');
      expect(triggerInlineAutofill).toHaveBeenCalledWith({
        tabId: 'tab-1',
        kind: 'password',
        itemId: 'e-single',
      });
      expect(showToast).toHaveBeenCalledWith(translateCached('en', 'vault.autofilledToast'), 'shield');
    });
    expect(openInternalPage).not.toHaveBeenCalled();
  });

  it('2. Locked vault with Windows Hello enabled auto-invokes unlockHello() and auto-fills single match', async () => {
    const api = createPreviewFallbackAPI();
    const helloStatusSpy = vi.spyOn(api.vault, 'helloStatus').mockResolvedValue({
      available: true,
      enabled: true,
    });
    const unlockHelloSpy = vi.spyOn(api.vault, 'unlockHello').mockResolvedValue(true);
    vi.spyOn(api.vault, 'getAutofillState').mockResolvedValue({
      tabId: 'tab-1',
      origin: 'https://login.example.com',
      hasForm: true,
      locked: false,
      initialized: true,
      entries: [makeEntry({ id: 'e-hello', username: 'hello@example.com' })],
    });
    const openInternalPage = vi.fn(async () => {});
    const triggerInlineAutofill = vi.fn(async (): Promise<InlineAutofillResult> => ({ ok: true }));

    await act(async () => {
      renderBanner({
        api,
        prompt: {
          tabId: 'tab-1',
          origin: 'https://login.example.com',
          kind: 'password',
          locked: true,
          initialized: true,
        },
        openInternalPage,
        triggerInlineAutofill,
      });
    });

    await waitFor(() => {
      expect(helloStatusSpy).toHaveBeenCalledTimes(1);
      expect(unlockHelloSpy).toHaveBeenCalledTimes(1);
      expect(triggerInlineAutofill).toHaveBeenCalledWith({
        tabId: 'tab-1',
        kind: 'password',
        itemId: 'e-hello',
      });
    });
    expect(openInternalPage).not.toHaveBeenCalled();
  });

  it('3. Windows Hello unlock with multiple matching logins morphs into picker and fills selected second account', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.vault, 'helloStatus').mockResolvedValue({
      available: true,
      enabled: true,
    });
    vi.spyOn(api.vault, 'unlockHello').mockResolvedValue(true);
    vi.spyOn(api.vault, 'getAutofillState').mockResolvedValue({
      tabId: 'tab-1',
      origin: 'https://login.example.com',
      hasForm: true,
      locked: false,
      initialized: true,
      entries: [
        makeEntry({ id: 'e-1', username: 'first@example.com', title: 'First Account' }),
        makeEntry({ id: 'e-2', username: 'second@example.com', title: 'Second Account' }),
      ],
    });
    const triggerInlineAutofill = vi.fn(async (): Promise<InlineAutofillResult> => ({ ok: true }));
    const dismissInlineAutofillPrompt = vi.fn();

    await act(async () => {
      renderBanner({
        api,
        prompt: {
          tabId: 'tab-1',
          origin: 'https://login.example.com',
          kind: 'password',
          locked: true,
          initialized: true,
        },
        triggerInlineAutofill,
        dismissInlineAutofillPrompt,
      });
    });

    const secondBtn = await screen.findByRole('button', { name: /second@example\.com/i });
    expect(triggerInlineAutofill).not.toHaveBeenCalled();
    expect(dismissInlineAutofillPrompt).not.toHaveBeenCalled();

    await act(async () => {
      fireEvent.click(secondBtn);
    });
    await waitFor(() => {
      expect(triggerInlineAutofill).toHaveBeenCalledWith({
        tabId: 'tab-1',
        kind: 'password',
        itemId: 'e-2',
      });
    });
  });

  it('4. Windows Hello failure falls back cleanly to inline master password input and supports retry', async () => {
    const api = createPreviewFallbackAPI();
    vi.spyOn(api.vault, 'helloStatus').mockResolvedValue({
      available: true,
      enabled: true,
    });
    const unlockHelloSpy = vi
      .spyOn(api.vault, 'unlockHello')
      .mockResolvedValueOnce(false)
      .mockResolvedValueOnce(true);
    vi.spyOn(api.vault, 'getAutofillState').mockResolvedValue({
      tabId: 'tab-1',
      origin: 'https://login.example.com',
      hasForm: true,
      locked: false,
      initialized: true,
      entries: [makeEntry({ id: 'e-retry', username: 'retry@example.com' })],
    });
    const triggerInlineAutofill = vi.fn(async (): Promise<InlineAutofillResult> => ({ ok: true }));

    await act(async () => {
      renderBanner({
        api,
        prompt: {
          tabId: 'tab-1',
          origin: 'https://login.example.com',
          kind: 'password',
          locked: true,
          initialized: true,
        },
        triggerInlineAutofill,
      });
    });

    await waitFor(() => {
      expect(screen.getByRole('alert').textContent).toContain(
        translateCached('en', 'vault.helloFailedFallback')
      );
      expect(screen.getByLabelText(translateCached('en', 'vault.masterPlaceholder'))).toBeTruthy();
    });

    const retryBtn = screen.getByRole('button', {
      name: translateCached('en', 'vault.unlockHelloBtn'),
    });
    await act(async () => {
      fireEvent.click(retryBtn);
    });

    await waitFor(() => {
      expect(unlockHelloSpy).toHaveBeenCalledTimes(2);
      expect(triggerInlineAutofill).toHaveBeenCalledWith({
        tabId: 'tab-1',
        kind: 'password',
        itemId: 'e-retry',
      });
    });
  });

  it('5. Field-anchored positioning renders below anchorRect.y and flips above anchorRect.top near bottom', async () => {
    const belowPlacement = computeInlineAnchorStyle(
      { x: 300, top: 180, y: 216, width: 260, height: 36 },
      { locked: true, viewportWidth: 1280, viewportHeight: 720, isRtl: false }
    );
    expect(belowPlacement.anchored).toBe(true);
    expect(belowPlacement.flippedAbove).toBe(false);
    expect(belowPlacement.style?.top).toBe('222px');
    expect(belowPlacement.style?.left).toBe('300px');

    const flippedPlacement = computeInlineAnchorStyle(
      { x: 300, top: 610, y: 646, width: 260, height: 36 },
      { locked: true, viewportWidth: 1280, viewportHeight: 720, isRtl: false }
    );
    expect(flippedPlacement.anchored).toBe(true);
    expect(flippedPlacement.flippedAbove).toBe(true);
    expect(flippedPlacement.style?.bottom).toBe('116px');
    expect(flippedPlacement.style?.top).toBe('auto');

    await act(async () => {
      renderBanner({
        prompt: {
          tabId: 'tab-1',
          origin: 'https://login.example.com',
          kind: 'password',
          locked: false,
          anchorRect: { x: 300, top: 610, y: 646, width: 260, height: 36 },
          entries: [makeEntry({ id: 'e-flip' })],
        },
      });
    });
    const region = screen.getByRole('region', { name: translateCached('en', 'vault.inlineTitle') });
    expect(region.getAttribute('data-inline-anchored')).toBe('true');
    expect(region.getAttribute('data-inline-flipped')).toBe('true');
  });

  it('6. Unlocked entry with hasTotp copies 2FA code without navigating; Manage Vault opens vault; Escape dismisses', async () => {
    const api = createPreviewFallbackAPI();
    const getTotpSpy = vi.spyOn(api.vault, 'getTotp').mockResolvedValue({
      code: '482910',
      remainingSecs: 20,
      period: 30,
    });
    const writeTextSpy = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: writeTextSpy, readText: vi.fn(async () => '482910') },
    });
    const openInternalPage = vi.fn(async () => {});
    const dismissInlineAutofillPrompt = vi.fn();

    await act(async () => {
      renderBanner({
        api,
        prompt: {
          tabId: 'tab-1',
          origin: 'https://login.example.com',
          kind: 'password',
          locked: false,
          entries: [makeEntry({ id: 'e-2fa', username: 'totp@example.com', hasTotp: true })],
        },
        openInternalPage,
        dismissInlineAutofillPrompt,
      });
    });

    const copy2faBtn = screen.getByRole('button', {
      name: `${translateCached('en', 'vault.copy2fa')}: totp@example.com`,
    });
    await act(async () => {
      fireEvent.click(copy2faBtn);
    });
    await waitFor(() => {
      expect(getTotpSpy).toHaveBeenCalledWith('e-2fa');
      expect(writeTextSpy).toHaveBeenCalledWith('482910');
    });
    expect(openInternalPage).not.toHaveBeenCalled();
    expect(dismissInlineAutofillPrompt).not.toHaveBeenCalled();

    const manageBtn = screen.getByRole('button', {
      name: translateCached('en', 'vault.inlineManageVault'),
    });
    await act(async () => {
      fireEvent.click(manageBtn);
    });
    expect(openInternalPage).toHaveBeenCalledWith('vault');
    expect(dismissInlineAutofillPrompt).toHaveBeenCalledTimes(1);

    const region = screen.getByRole('region', { name: translateCached('en', 'vault.inlineTitle') });
    await act(async () => {
      fireEvent.keyDown(region, { key: 'Escape' });
    });
    expect(dismissInlineAutofillPrompt).toHaveBeenCalledTimes(2);
  });

  it('7. Post-unlock single card and single address auto-fill immediately', async () => {
    const cardApi = createPreviewFallbackAPI();
    vi.spyOn(cardApi.vault, 'helloStatus').mockResolvedValue({ available: false, enabled: false });
    vi.spyOn(cardApi.vault, 'unlock').mockResolvedValue(true);
    vi.spyOn(cardApi.vault, 'getCards').mockResolvedValue([makeCard({ id: 'card-auto' })]);
    const cardTrigger = vi.fn(async (): Promise<InlineAutofillResult> => ({ ok: true }));

    let first!: ReturnType<typeof renderBanner>;
    await act(async () => {
      first = renderBanner({
        api: cardApi,
        prompt: {
          tabId: 'tab-1',
          origin: 'https://checkout.example.com',
          kind: 'card',
          locked: true,
          initialized: true,
        },
        triggerInlineAutofill: cardTrigger,
      });
      await Promise.resolve();
    });
    const cardPw = screen.getByLabelText(translateCached('en', 'vault.masterPlaceholder'));
    await act(async () => {
      fireEvent.change(cardPw, { target: { value: 'StrongMaster#2026' } });
      fireEvent.submit(cardPw.closest('form')!);
    });
    await waitFor(() => {
      expect(cardTrigger).toHaveBeenCalledWith({
        tabId: 'tab-1',
        kind: 'card',
        itemId: 'card-auto',
      });
    });
    first.unmount();

    const addrApi = createPreviewFallbackAPI();
    vi.spyOn(addrApi.vault, 'helloStatus').mockResolvedValue({ available: false, enabled: false });
    vi.spyOn(addrApi.vault, 'unlock').mockResolvedValue(true);
    vi.spyOn(addrApi.vault, 'getAddresses').mockResolvedValue([makeAddress({ id: 'addr-auto' })]);
    const addrTrigger = vi.fn(async (): Promise<InlineAutofillResult> => ({ ok: true }));

    await act(async () => {
      renderBanner({
        api: addrApi,
        prompt: {
          tabId: 'tab-1',
          origin: 'https://checkout.example.com',
          kind: 'address',
          locked: true,
          initialized: true,
        },
        triggerInlineAutofill: addrTrigger,
      });
      await Promise.resolve();
    });
    const addrPw = screen.getByLabelText(translateCached('en', 'vault.masterPlaceholder'));
    await act(async () => {
      fireEvent.change(addrPw, { target: { value: 'StrongMaster#2026' } });
      fireEvent.submit(addrPw.closest('form')!);
    });
    await waitFor(() => {
      expect(addrTrigger).toHaveBeenCalledWith({
        tabId: 'tab-1',
        kind: 'address',
        itemId: 'addr-auto',
      });
    });
  });
});
