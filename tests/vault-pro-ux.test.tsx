// @vitest-environment happy-dom
import React, { useState } from 'react';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { BrowserSettings } from '@shared/types';
import type { VaultCard, VaultCardSummary, VaultStatus } from '@shared/security-types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
  ToastListContext,
} from '../src/renderer/src/store/contexts';
import type { ToastTone } from '../src/renderer/src/store/types';
import { VaultUnlockScreen } from '../src/renderer/src/components/vault/VaultUnlockScreen';
import { VaultRecoveryKeyModal } from '../src/renderer/src/components/vault/VaultRecoveryKeyModal';
import { VaultImportExportModal } from '../src/renderer/src/components/vault/VaultImportExportModal';
import { VaultGeneratorDrawer } from '../src/renderer/src/components/vault/VaultGeneratorDrawer';
import {
  CLIPBOARD_TIMEOUT_STORAGE_KEY,
  loadClipboardTimeoutSecs,
  normalizeVaultOrigin,
} from '../src/renderer/src/components/vault/vaultUtils';
import { VaultPage } from '../src/renderer/src/components/pages/VaultPage';

function TestWrapper({
  children,
  api,
  onToast,
}: {
  children: React.ReactNode;
  api: AetherAPI;
  onToast?: (msg: string, tone?: ToastTone) => void;
}) {
  const [settings] = useState<BrowserSettings>({
    ...DEFAULT_SETTINGS,
    language: 'en',
  });
  return (
    <ApiContext.Provider value={api}>
      <SettingsCoreContext.Provider
        value={{
          settings,
          accentId: 'indigo',
          setAccentId: vi.fn(),
          customAccentHex: '#6366f1',
          setCustomAccentHex: vi.fn(),
          hydrated: true,
        }}
      >
        <TabsCoreContext.Provider
          value={{
            ready: true,
            tabs: [],
            workspaceTabs: [],
            activeTabId: null,
            activeTab: null,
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
          }}
        >
          <ToastListContext.Provider value={{ toasts: [] }}>
            <ToastActionsContext.Provider
              value={{
                showToast: onToast ?? vi.fn(),
                dismissToast: vi.fn(),
              }}
            >
              <I18nProvider>{children}</I18nProvider>
            </ToastActionsContext.Provider>
          </ToastListContext.Provider>
        </TabsCoreContext.Provider>
      </SettingsCoreContext.Provider>
    </ApiContext.Provider>
  );
}

describe('Vault Pro UX', () => {
  beforeEach(async () => {
    resetLocaleCache();
    resetAetherAPICache();
    localStorage.clear();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it('normalizeVaultOrigin auto-prepends https:// for bare domains and rejects unsafe schemes', () => {
    expect(normalizeVaultOrigin('')).toBe('');
    expect(normalizeVaultOrigin('github.com')).toBe('https://github.com');
    expect(normalizeVaultOrigin('github.com/settings/tokens')).toBe('https://github.com');
    expect(normalizeVaultOrigin('http://localhost:3000/login')).toBe('http://localhost:3000');
    expect(normalizeVaultOrigin('localhost:8080')).toBe('http://localhost:8080');
    expect(normalizeVaultOrigin('javascript:alert(1)')).toBeNull();
    expect(normalizeVaultOrigin('data:text/html,hi')).toBeNull();
    expect(normalizeVaultOrigin('file:///etc/passwd')).toBeNull();
    expect(normalizeVaultOrigin('vbscript:msgbox(1)')).toBeNull();
    expect(normalizeVaultOrigin('about:blank')).toBeNull();
    expect(normalizeVaultOrigin('blob:https://example.com/123')).toBeNull();
    expect(normalizeVaultOrigin('https://evil.com\u0000')).toBeNull();
  });

  it('3-mode onboarding renders Recommended seamless, Hello (when available), and expandable master-password setup', async () => {
    const onSetupMode = vi.fn(async () => ({ ok: true }));
    const { rerender } = render(
      <TestWrapper api={createPreviewFallbackAPI()}>
        <VaultUnlockScreen
          isSetup
          busy={false}
          lockoutSecs={0}
          error=""
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => true)}
          helloStatus={{ available: true, enabled: false, biometricType: 'windows-hello' }}
          onSetupMode={onSetupMode}
        />
      </TestWrapper>
    );

    expect(screen.getByText(translateCached('en', 'vault.recommendedBadge'))).toBeTruthy();
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.modeSeamlessCta') })
    );
    await waitFor(() => {
      expect(onSetupMode).toHaveBeenCalledWith({ mode: 'device-seamless' });
    });

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.modeHelloCta') })
    );
    await waitFor(() => {
      expect(onSetupMode).toHaveBeenCalledWith({ mode: 'device-hello' });
    });

    // Expand Master Password form and submit with Hello enabled
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.modeMasterCta') })
    );
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.masterPlaceholder')), {
      target: { value: 'SuperStrong#2026' },
    });
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.confirmPlaceholder')), {
      target: { value: 'SuperStrong#2026' },
    });
    fireEvent.click(
      screen.getByRole('checkbox', { name: translateCached('en', 'vault.enableHelloDuringSetup') })
    );
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.initBtn') }));
    await waitFor(() => {
      expect(onSetupMode).toHaveBeenCalledWith({
        mode: 'master-password',
        masterPassword: 'SuperStrong#2026',
        enableHello: true,
      });
    });

    // Hide device-hello card when Hello is unavailable
    rerender(
      <TestWrapper api={createPreviewFallbackAPI()}>
        <VaultUnlockScreen
          isSetup
          busy={false}
          lockoutSecs={0}
          error=""
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => true)}
          helloStatus={{ available: false, enabled: false }}
          onSetupMode={onSetupMode}
        />
      </TestWrapper>
    );
    expect(
      screen.queryByRole('button', { name: translateCached('en', 'vault.modeHelloCta') })
    ).toBeNull();
  });

  it('adaptive unlock supports device-seamless 1-click unlock and device-hello recovery key toggle', async () => {
    const onUnlockDevice = vi.fn(async () => true);
    const onUnlockHello = vi.fn(async () => true);
    const api = createPreviewFallbackAPI();

    const { rerender } = render(
      <TestWrapper api={api}>
        <VaultUnlockScreen
          isSetup={false}
          busy={false}
          lockoutSecs={0}
          error=""
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => true)}
          protectionMode="device-seamless"
          onUnlockDevice={onUnlockDevice}
        />
      </TestWrapper>
    );

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.unlockDeviceBtn') })
    );
    await waitFor(() => {
      expect(onUnlockDevice).toHaveBeenCalledWith();
    });

    rerender(
      <TestWrapper api={api}>
        <VaultUnlockScreen
          isSetup={false}
          busy={false}
          lockoutSecs={0}
          error=""
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => true)}
          protectionMode="device-hello"
          helloStatus={{ available: true, enabled: true }}
          onUnlockHello={onUnlockHello}
          onUnlockDevice={onUnlockDevice}
        />
      </TestWrapper>
    );

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.unlockRecoveryToggle') })
    );
    const recoveryInput = screen.getByLabelText(
      translateCached('en', 'vault.recoveryKeyPlaceholder')
    );
    fireEvent.change(recoveryInput, { target: { value: 'AETH-AAAA-BBBB-CCCC-DDDD' } });
    fireEvent.submit(recoveryInput.closest('form')!);
    await waitFor(() => {
      expect(onUnlockDevice).toHaveBeenCalledWith('AETH-AAAA-BBBB-CCCC-DDDD');
    });
  });

  it('VaultRecoveryKeyModal displays key, copies, downloads .txt blob, and confirms', async () => {
    const recoveryKey = 'AETH-1234-5678-90AB-CDEF';
    const onConfirm = vi.fn();
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText, readText: vi.fn(async () => recoveryKey) },
      configurable: true,
    });
    const createObjectURL = vi.fn(() => 'blob:mock-recovery');
    const revokeObjectURL = vi.fn();
    Object.defineProperty(URL, 'createObjectURL', { value: createObjectURL, configurable: true });
    Object.defineProperty(URL, 'revokeObjectURL', { value: revokeObjectURL, configurable: true });

    render(
      <TestWrapper api={createPreviewFallbackAPI()}>
        <VaultRecoveryKeyModal open recoveryKey={recoveryKey} onConfirm={onConfirm} />
      </TestWrapper>
    );

    expect(screen.getByTestId('recovery-key-value').textContent).toBe(recoveryKey);

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.copy') }));
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(recoveryKey);
    });

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.recoveryKeyDownload') })
    );
    expect(createObjectURL).toHaveBeenCalledTimes(1);
    expect(revokeObjectURL).toHaveBeenCalledWith('blob:mock-recovery');

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.recoveryKeyConfirmed') })
    );
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('VaultSecurityView switches protection mode, toggles requireVerifyOnReveal, and persists clipboard timeout', async () => {
    const api = createPreviewFallbackAPI();
    await api.vault.setupMode({ mode: 'device-seamless' });
    const switchSpy = vi.spyOn(api.vault, 'switchMode');

    render(
      <TestWrapper api={api}>
        <VaultPage url="aether://vault" />
      </TestWrapper>
    );

    fireEvent.click(
      await screen.findByRole('button', { name: translateCached('en', 'vault.navSecurity') })
    );
    expect(await screen.findByText(translateCached('en', 'vault.securityTitle'))).toBeTruthy();

    // Toggle requireVerifyOnReveal
    fireEvent.click(
      screen.getByRole('checkbox', { name: translateCached('en', 'vault.requireVerifyOnReveal') })
    );
    await waitFor(() => {
      expect(switchSpy).toHaveBeenCalledWith({
        targetMode: 'device-seamless',
        requireVerifyOnReveal: true,
      });
    });

    // Change clipboard auto-clear timeout and verify localStorage persistence
    const timeoutSelect = screen.getByLabelText(translateCached('en', 'vault.clipboardTimeout'));
    fireEvent.change(timeoutSelect, { target: { value: '60' } });
    expect(localStorage.getItem(CLIPBOARD_TIMEOUT_STORAGE_KEY)).toBe('60');
    expect(loadClipboardTimeoutSecs()).toBe(60);

    // Switch to device-hello mode (displays recovery key modal!)
    fireEvent.click(
      screen.getByRole('button', { name: new RegExp(translateCached('en', 'vault.modeHelloTitle')) })
    );
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.switchModeConfirm') })
    );
    await waitFor(() => {
      expect(switchSpy).toHaveBeenCalledWith({ targetMode: 'device-hello' });
      expect(screen.getByTestId('recovery-key-value')).toBeTruthy();
    });
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.recoveryKeyConfirmed') })
    );
  });

  it('visual payment cards render SVG chip and copy Card Number, CVC, and Cardholder', async () => {
    const api = createPreviewFallbackAPI();
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText, readText: vi.fn(async () => '') },
      configurable: true,
    });
    const status: VaultStatus = {
      initialized: true,
      unlocked: true,
      entryCount: 0,
      usesSafeStorage: true,
      autoLockMinutes: 15,
      protectionMode: 'device-seamless',
      hasMasterPassword: false,
    };
    const cardSummary: VaultCardSummary = {
      id: 'card-v1',
      label: 'Travel Visa',
      cardholderName: 'Ada Lovelace',
      brand: 'Visa',
      last4: '4242',
      expMonth: 11,
      expYear: 2029,
      createdAt: Date.now(),
      updatedAt: Date.now(),
    };
    const fullCard: VaultCard = {
      ...cardSummary,
      cardNumber: '4111222233334242',
      cvc: '321',
    };
    vi.spyOn(api.vault, 'getStatus').mockResolvedValue(status);
    vi.spyOn(api.vault, 'list').mockResolvedValue([]);
    vi.spyOn(api.vault, 'getCards').mockResolvedValue([cardSummary]);
    vi.spyOn(api.vault, 'getCard').mockResolvedValue(fullCard);

    render(
      <TestWrapper api={api}>
        <VaultPage url="aether://vault" />
      </TestWrapper>
    );

    fireEvent.click(
      await screen.findByRole('button', { name: new RegExp(translateCached('en', 'vault.tabCards')) })
    );
    expect(await screen.findByText('Travel Visa')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.copyCardNumber') }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('4111222233334242'));

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.copyCardCvc') }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('321'));

    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.copyCardholder') }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('Ada Lovelace'));
  });

  it('Secure Notes CRUD saves without origin/username/password and excludes notes from Logins tab', async () => {
    const api = createPreviewFallbackAPI();
    await api.vault.setupMode({ mode: 'device-seamless' });
    await api.vault.save({
      title: 'GitHub',
      origin: 'https://github.com',
      username: 'ada',
      password: 'VeryStrongPassword#99',
      category: 'login',
    });

    render(
      <TestWrapper api={api}>
        <VaultPage url="aether://vault" />
      </TestWrapper>
    );

    // Logins tab initially shows GitHub
    expect((await screen.findAllByText('GitHub')).length).toBeGreaterThanOrEqual(1);

    // Navigate to Secure Notes tab and create a note
    fireEvent.click(
      screen.getByRole('button', { name: new RegExp(translateCached('en', 'vault.navNotes')) })
    );
    fireEvent.click(
      (await screen.findAllByRole('button', { name: translateCached('en', 'vault.newNote') }))[0]!
    );

    fireEvent.change(
      await screen.findByPlaceholderText(translateCached('en', 'vault.newNote')),
      {
        target: { value: 'Wi-Fi Backup' },
      }
    );
    fireEvent.change(
      screen.getByPlaceholderText(translateCached('en', 'vault.noteContentPlaceholder')),
      { target: { value: 'Router PIN: 994411' } }
    );
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.saveEncrypted') }));

    expect((await screen.findAllByText('Wi-Fi Backup')).length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText('Router PIN: 994411').length).toBeGreaterThanOrEqual(1);

    // Switch back to Logins tab — note must be excluded!
    fireEvent.click(
      screen.getByRole('button', { name: new RegExp(translateCached('en', 'vault.tabLogins')) })
    );
    expect((await screen.findAllByText('GitHub')).length).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText('Wi-Fi Backup')).toBeNull();
  });

  it('VaultGeneratorDrawer switches to passphrase mode and calls onGenerate', async () => {
    const onChangeMode = vi.fn();
    const onChangeWordCount = vi.fn();
    const onChangeSeparator = vi.fn();
    const onGenerate = vi.fn();

    render(
      <TestWrapper api={createPreviewFallbackAPI()}>
        <VaultGeneratorDrawer
          genMode="passphrase"
          onChangeMode={onChangeMode}
          genLength={20}
          genUpper
          genLower
          genNumbers
          genSymbols
          genWordCount={5}
          genSeparator="."
          genCapitalize
          genIncludeNumber
          generatedPreview="Correct.Horse.Battery.Staple.42"
          showForm={false}
          onChangeLength={vi.fn()}
          onChangeUpper={vi.fn()}
          onChangeLower={vi.fn()}
          onChangeNumbers={vi.fn()}
          onChangeSymbols={vi.fn()}
          onChangeWordCount={onChangeWordCount}
          onChangeSeparator={onChangeSeparator}
          onGenerate={onGenerate}
          onCopy={vi.fn()}
          onClose={vi.fn()}
        />
      </TestWrapper>
    );

    expect(screen.getByLabelText(translateCached('en', 'vault.genWordCount'))).toBeTruthy();
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.genWordCount')), {
      target: { value: '6' },
    });
    expect(onChangeWordCount).toHaveBeenCalledWith(6);

    fireEvent.click(
      screen.getByRole('button', { name: `${translateCached('en', 'vault.genSeparator')} _` })
    );
    expect(onChangeSeparator).toHaveBeenCalledWith('_');

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.genModeRandom') })
    );
    expect(onChangeMode).toHaveBeenCalledWith('random');
  });

  it('VaultImportExportModal imports CSV file and exports JSON via Blob download', async () => {
    const api = createPreviewFallbackAPI();
    await api.vault.setupMode({ mode: 'device-seamless' });
    const importSpy = vi.spyOn(api.vault, 'importPasswords').mockResolvedValue({
      ok: true,
      imported: 2,
      skipped: 1,
      total: 3,
    });
    const exportSpy = vi.spyOn(api.vault, 'exportPasswords').mockResolvedValue({
      ok: true,
      content: '[{"title":"GitHub"}]',
      count: 1,
    });
    const onImported = vi.fn();
    const createObjectURL = vi.fn(() => 'blob:mock-export');
    const revokeObjectURL = vi.fn();
    Object.defineProperty(URL, 'createObjectURL', { value: createObjectURL, configurable: true });
    Object.defineProperty(URL, 'revokeObjectURL', { value: revokeObjectURL, configurable: true });

    render(
      <TestWrapper api={api}>
        <VaultImportExportModal open onClose={vi.fn()} onImported={onImported} />
      </TestWrapper>
    );

    const fileInput = screen.getByLabelText(
      translateCached('en', 'vault.importChooseFile')
    ) as HTMLInputElement;
    const csvFile = {
      name: 'passwords.csv',
      text: async () => 'name,url,username,password\nGitHub,https://github.com,ada,Secret#1234',
    } as unknown as File;
    fireEvent.change(fileInput, { target: { files: [csvFile] } });

    await waitFor(() => {
      expect(importSpy).toHaveBeenCalledTimes(1);
      expect(onImported).toHaveBeenCalledTimes(1);
      expect(
        screen.getByText(
          translateCached('en', 'vault.importSuccess', { imported: 2, skipped: 1 })
        )
      ).toBeTruthy();
    });

    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.exportJsonBtn') })
    );
    await waitFor(() => {
      expect(exportSpy).toHaveBeenCalledWith('json');
      expect(createObjectURL).toHaveBeenCalledTimes(1);
      expect(revokeObjectURL).toHaveBeenCalledWith('blob:mock-export');
      expect(
        screen.getByText(translateCached('en', 'vault.exportSuccess', { count: 1 }))
      ).toBeTruthy();
    });
  });

  it('VaultPage focuses search on `/` shortcut and renders empty Passkeys view gracefully', async () => {
    const api = createPreviewFallbackAPI();
    await api.vault.setupMode({ mode: 'device-seamless' });
    await api.vault.save({
      title: 'Example',
      origin: 'https://example.com',
      username: 'user@example.com',
      password: 'VeryStrongPassword#99',
      category: 'login',
    });

    render(
      <TestWrapper api={api}>
        <VaultPage url="aether://vault" />
      </TestWrapper>
    );

    const searchInput = await screen.findByLabelText(
      translateCached('en', 'vault.searchPlaceholder')
    );
    fireEvent.keyDown(window, { key: '/' });
    expect(document.activeElement).toBe(searchInput);

    fireEvent.click(
      screen.getByRole('button', { name: new RegExp(translateCached('en', 'vault.navPasskeys')) })
    );
    expect(await screen.findByText(translateCached('en', 'vault.passkeysEmpty'))).toBeTruthy();
    expect(screen.getByText(translateCached('en', 'vault.sshKeysEmpty'))).toBeTruthy();
  });
});
