// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS } from '@shared/constants';
import type { PermissionPromptPayload } from '@shared/security-types';
import { PermissionPromptBanner } from '../src/renderer/src/components/PermissionPromptBanner';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  OverlayCoreContext,
  SettingsCoreContext,
} from '../src/renderer/src/store/useBrowserStore';
import { PermissionPromptProvider } from '../src/renderer/src/store/auxiliaryProviders';
import type { OverlayCoreContextValue, SettingsCoreContextValue } from '../src/renderer/src/store/types';

function makeOverlayCore(): OverlayCoreContextValue {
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
  };
}

function makeSettingsCore(): SettingsCoreContextValue {
  return {
    settings: { ...DEFAULT_SETTINGS, language: 'en' },
    accentId: 'indigo',
    setAccentId: vi.fn(),
    customAccentHex: '',
    setCustomAccentHex: vi.fn(),
    hydrated: true,
  };
}

describe('PermissionPromptBanner external protocol prompts', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    resetLocaleCache();
    resetAetherAPICache();
    vi.restoreAllMocks();
  });

  it('displays targetAppName and protocolScheme badge for openExternal prompts and submits allow with remember=false by default', async () => {
    let promptCb: ((payload: PermissionPromptPayload) => void) | null = null;
    const respondPermissionPrompt = vi.fn().mockResolvedValue({ ok: true });
    const base = createPreviewFallbackAPI();
    const api = {
      ...base,
      security: {
        ...base.security,
        respondPermissionPrompt,
      },
      on: {
        ...base.on,
        permissionPrompt: (cb: (payload: PermissionPromptPayload) => void) => {
          promptCb = cb;
          return () => {
            promptCb = null;
          };
        },
      },
    };

    const Harness: React.FC = () => (
      <ApiContext.Provider value={api}>
        <SettingsCoreContext.Provider value={makeSettingsCore()}>
          <I18nProvider>
            <OverlayCoreContext.Provider value={makeOverlayCore()}>
              <PermissionPromptProvider api={api}>
                <PermissionPromptBanner />
              </PermissionPromptProvider>
            </OverlayCoreContext.Provider>
          </I18nProvider>
        </SettingsCoreContext.Provider>
      </ApiContext.Provider>
    );

    render(<Harness />);

    expect(screen.queryByRole('region')).toBeNull();

    act(() => {
      promptCb?.({
        requestId: 'req-ext-1',
        tabId: 'tab-1',
        origin: 'https://vault.example.com',
        permission: 'openExternal',
        protocolScheme: 'sslauncher',
        targetAppName: 'Secret Server Protocol Handler',
      });
    });

    await waitFor(() => {
      expect(screen.getByRole('region')).toBeTruthy();
    });

    expect(screen.getByText('Open Secret Server Protocol Handler')).toBeTruthy();
    expect(screen.getByText('sslauncher://')).toBeTruthy();
    expect(
      screen.getByText('https://vault.example.com — Open Secret Server Protocol Handler')
    ).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: en['permissions.allow'] }));

    await waitFor(() => {
      expect(respondPermissionPrompt).toHaveBeenCalledWith({
        requestId: 'req-ext-1',
        origin: 'https://vault.example.com',
        permission: 'openExternal',
        decision: 'allow',
        remember: false,
      });
    });
  });
});
