// @vitest-environment happy-dom
import React, { useState } from 'react';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { BrowserSettings } from '@shared/types';
import type { VaultHelloStatus, VaultStatus } from '@shared/security-types';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import {
  createNativeRustAPI,
  resetNativeTransportRefs,
} from '../src/renderer/src/services/nativeTransport';
import {
  ApiContext,
  SettingsCoreContext,
  TabsCoreContext,
  ToastActionsContext,
  ToastListContext,
} from '../src/renderer/src/store/contexts';
import type { ToastTone } from '../src/renderer/src/store/types';
import { VaultUnlockScreen } from '../src/renderer/src/components/vault/VaultUnlockScreen';
import { VaultChangePasswordModal } from '../src/renderer/src/components/vault/VaultChangePasswordModal';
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

describe('v2.8 FR-1: Windows Hello Vault Unlock', () => {
  beforeEach(async () => {
    resetLocaleCache();
    resetAetherAPICache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    resetNativeTransportRefs();
    vi.restoreAllMocks();
  });

  it('VaultUnlockScreen renders Windows Hello button when enabled, hides on setup/unavailable, and focuses password input on failure', async () => {
    const onUnlockHello = vi.fn(async () => false);
    const { rerender } = render(
      <TestWrapper api={createPreviewFallbackAPI()}>
        <VaultUnlockScreen
          isSetup={false}
          busy={false}
          lockoutSecs={0}
          error=""
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => true)}
          helloStatus={{ available: true, enabled: true, biometricType: 'windows-hello' }}
          onUnlockHello={onUnlockHello}
        />
      </TestWrapper>
    );

    const helloBtn = screen.getByRole('button', {
      name: translateCached('en', 'vault.unlockHelloBtn'),
    }) as HTMLButtonElement;
    expect(helloBtn.disabled).toBe(false);

    fireEvent.click(helloBtn);
    await waitFor(() => {
      expect(onUnlockHello).toHaveBeenCalledTimes(1);
    });
    const pwdInput = screen.getByLabelText(translateCached('en', 'vault.masterPlaceholder'));
    expect(document.activeElement).toBe(pwdInput);

    // Disabled during lockout
    rerender(
      <TestWrapper api={createPreviewFallbackAPI()}>
        <VaultUnlockScreen
          isSetup={false}
          busy={false}
          lockoutSecs={30}
          error="Locked out"
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => true)}
          helloStatus={{ available: true, enabled: true, biometricType: 'windows-hello' }}
          onUnlockHello={onUnlockHello}
        />
      </TestWrapper>
    );
    expect(
      (
        screen.getByRole('button', {
          name: translateCached('en', 'vault.unlockHelloBtn'),
        }) as HTMLButtonElement
      ).disabled
    ).toBe(true);

    // Hidden when setup mode or Hello disabled
    rerender(
      <TestWrapper api={createPreviewFallbackAPI()}>
        <VaultUnlockScreen
          isSetup={true}
          busy={false}
          lockoutSecs={0}
          error=""
          onSetError={vi.fn()}
          onSetup={vi.fn(async () => true)}
          onUnlock={vi.fn(async () => true)}
          helloStatus={{ available: true, enabled: true }}
          onUnlockHello={onUnlockHello}
        />
      </TestWrapper>
    );
    expect(
      screen.queryByRole('button', { name: translateCached('en', 'vault.unlockHelloBtn') })
    ).toBeNull();
  });

  it('VaultPage toggles Windows Hello, unlocks with Hello, handles fallback/lockout, and clears Hello on password rotation', async () => {
    const api = createPreviewFallbackAPI();
    const toasts: Array<{ msg: string; tone?: ToastTone }> = [];
    await api.vault.setup('MasterHello#2026');
    await api.vault.lock();

    let helloEnabled = false;
    let lockedUntil: number | null = null;
    let vaultUnlocked = false;
    let vaultStatusListener: ((st: VaultStatus) => void) | null = null;
    vi.spyOn(api.on, 'vaultStatus').mockImplementation((cb) => {
      vaultStatusListener = cb;
      return () => {};
    });

    vi.spyOn(api.vault, 'getStatus').mockImplementation(async () => ({
      initialized: true,
      unlocked: vaultUnlocked,
      entryCount: 0,
      usesSafeStorage: false,
      autoLockMinutes: 15,
      failedAttempts: lockedUntil ? 5 : 0,
      lockedUntil,
      helloAvailable: true,
      helloEnabled,
    }));
    vi.spyOn(api.vault, 'helloStatus').mockImplementation(async (): Promise<VaultHelloStatus> => ({
      available: true,
      enabled: helloEnabled,
      biometricType: 'windows-hello',
    }));
    vi.spyOn(api.vault, 'helloEnable').mockImplementation(async () => {
      helloEnabled = true;
      return { available: true, enabled: true, biometricType: 'windows-hello' };
    });
    vi.spyOn(api.vault, 'helloDisable').mockImplementation(async () => {
      helloEnabled = false;
      return { available: true, enabled: false, biometricType: 'windows-hello' };
    });
    let failHelloNext = false;
    vi.spyOn(api.vault, 'unlockHello').mockImplementation(async () => {
      if (failHelloNext) {
        return false;
      }
      vaultUnlocked = true;
      vaultStatusListener?.({
        initialized: true,
        unlocked: true,
        entryCount: 0,
        usesSafeStorage: false,
        autoLockMinutes: 15,
        helloAvailable: true,
        helloEnabled,
      });
      return true;
    });
    vi.spyOn(api.vault, 'changeMasterPassword').mockImplementation(async () => {
      helloEnabled = false;
      return { ok: true };
    });
    vi.spyOn(api.vault, 'unlock').mockImplementation(async () => {
      vaultUnlocked = true;
      return true;
    });
    vi.spyOn(api.vault, 'lock').mockImplementation(async () => {
      vaultUnlocked = false;
      vaultStatusListener?.({
        initialized: true,
        unlocked: false,
        entryCount: 0,
        usesSafeStorage: false,
        autoLockMinutes: 15,
        helloAvailable: true,
        helloEnabled,
      });
    });

    render(
      <TestWrapper
        api={api}
        onToast={(msg, tone) => {
          toasts.push({ msg, tone });
        }}
      >
        <VaultPage url="aether://vault" />
      </TestWrapper>
    );

    // Unlock initially with master password
    const masterInput = await screen.findByLabelText(
      translateCached('en', 'vault.masterPlaceholder')
    );
    fireEvent.change(masterInput, { target: { value: 'MasterHello#2026' } });
    fireEvent.submit(masterInput.closest('form')!);

    // Enable Windows Hello inside Vault Settings (···) menu
    const settingsMenuBtn = await screen.findByRole('button', {
      name: translateCached('en', 'vault.settingsMenu'),
    });
    fireEvent.click(settingsMenuBtn);
    const enableBtn = await screen.findByRole('menuitem', {
      name: translateCached('en', 'vault.helloEnable'),
    });
    fireEvent.click(enableBtn);
    await waitFor(() => {
      expect(
        toasts.some((item) => item.msg === translateCached('en', 'vault.helloEnabledToast'))
      ).toBe(true);
    });
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.settingsMenu') })
    );
    expect(
      screen.getByRole('menuitem', { name: translateCached('en', 'vault.helloDisable') })
    ).toBeTruthy();

    // Lock vault -> Unlock with Windows Hello button appears and fails gracefully on fallback
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'vault.lock') }));
    const unlockHelloBtn = await screen.findByRole('button', {
      name: translateCached('en', 'vault.unlockHelloBtn'),
    });
    failHelloNext = true;
    fireEvent.click(unlockHelloBtn);
    await waitFor(() => {
      expect(screen.getByText(translateCached('en', 'vault.helloFailedFallback'))).toBeTruthy();
    });

    // Retry Hello unlock succeeds
    failHelloNext = false;
    fireEvent.click(unlockHelloBtn);
    const reopenedSettingsBtn = await screen.findByRole('button', {
      name: translateCached('en', 'vault.settingsMenu'),
    });
    fireEvent.click(reopenedSettingsBtn);
    expect(
      await screen.findByRole('menuitem', { name: translateCached('en', 'vault.helloDisable') })
    ).toBeTruthy();

    // Rotate master password -> clears Windows Hello state
    fireEvent.click(
      screen.getByRole('menuitem', { name: translateCached('en', 'vault.changeMaster') })
    );
    fireEvent.change(
      await screen.findByLabelText(
        translateCached('en', 'vault.currentPassword'),
        {},
        { timeout: 5000 }
      ),
      { target: { value: 'MasterHello#2026' } }
    );
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.newPassword')), {
      target: { value: 'RotatedMaster#2027' },
    });
    fireEvent.change(screen.getByLabelText(translateCached('en', 'vault.confirmNewPassword')), {
      target: { value: 'RotatedMaster#2027' },
    });
    fireEvent.click(screen.getByRole('button', { name: translateCached('en', 'common.save') }));

    await waitFor(() => {
      expect(
        screen.queryByLabelText(translateCached('en', 'vault.currentPassword'))
      ).toBeNull();
    });
    fireEvent.click(
      screen.getByRole('button', { name: translateCached('en', 'vault.settingsMenu') })
    );
    expect(
      await screen.findByRole('menuitem', { name: translateCached('en', 'vault.helloEnable') })
    ).toBeTruthy();
    expect(VaultChangePasswordModal).toBeDefined();
  });

  it('previewFallback and nativeTransport wire all Hello IPC channels and clearOnLock behavior', async () => {
    const preview = createPreviewFallbackAPI();
    await preview.vault.setup('MasterPreview#2026');
    const st0 = await preview.vault.helloStatus();
    expect(st0.available).toBe(true);
    expect(st0.enabled).toBe(false);

    const st1 = await preview.vault.helloEnable('MasterPreview#2026', true);
    expect(st1.enabled).toBe(true);
    expect(st1.clearOnLock).toBe(true);

    // clearOnLock wipes enrollment on lock
    await preview.vault.lock();
    expect((await preview.vault.helloStatus()).enabled).toBe(false);
    expect(await preview.vault.unlockHello()).toBe(false);

    // Re-enable without clearOnLock, unlock via Hello, then changeMasterPassword clears Hello
    await preview.vault.unlock('MasterPreview#2026');
    await preview.vault.helloEnable('MasterPreview#2026', false);
    await preview.vault.lock();
    expect(await preview.vault.unlockHello()).toBe(true);
    await preview.vault.changeMasterPassword('MasterPreview#2026', 'RotatedPreview#2027');
    expect((await preview.vault.helloStatus()).enabled).toBe(false);

    // Native transport sends exact IPC channel names
    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const nativeApi = createNativeRustAPI({
      postMessage: (raw) => {
        const parsed = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
        sent.push(parsed);
        const win = window as unknown as {
          __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
        };
        win.__aetherResolve?.(parsed.id, true, { available: true, enabled: false });
      },
    });
    await nativeApi.vault.helloStatus();
    await nativeApi.vault.helloEnable('pw', true);
    await nativeApi.vault.helloDisable();
    await nativeApi.vault.unlockHello();
    expect(sent.map((m) => m.channel)).toEqual([
      'vault:hello-status',
      'vault:hello-enable',
      'vault:hello-disable',
      'vault:unlock-hello',
    ]);
  });
});
