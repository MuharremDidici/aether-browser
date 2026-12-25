// @vitest-environment happy-dom
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS } from '../src/shared/constants';
import type { AetherAPI } from '../src/shared/ipc';
import type { AppUpdateState } from '../src/shared/types';
import type { PermissionPromptPayload, TunnelStatus } from '../src/shared/security-types';
import { isSafeChromeImageSrc } from '../src/renderer/src/utils/format';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import {
  ApiContext,
  AppUpdateContext,
  DEFAULT_APP_UPDATE_STATE,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  OverlayCoreContext,
  PermissionPromptContext,
  SettingsCoreContext,
  ToastActionsContext,
  TunnelContext,
} from '../src/renderer/src/store/contexts';
import { AppUpdateProvider } from '../src/renderer/src/store/providers/AppUpdateProvider';
import { TunnelProvider } from '../src/renderer/src/store/providers/TunnelProvider';
import { UpdateBanner } from '../src/renderer/src/components/UpdateBanner';
import { PermissionPromptBanner } from '../src/renderer/src/components/PermissionPromptBanner';
import { PrivacySecuritySection } from '../src/renderer/src/components/settings/PrivacySecuritySection';
import * as TabContextMenuMod from '../src/renderer/src/components/TabContextMenu';
import { TabGroupContextMenu } from '../src/renderer/src/components/TabGroupContextMenu';
import { readSourceOrDir } from './sourceReadUtils';

const ROOT = resolve(__dirname, '..');
const COMPONENTS_DIR = join(ROOT, 'src', 'renderer', 'src', 'components');

function collectTsFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of readdirSync(dir)) {
    const fullPath = join(dir, entry);
    const st = statSync(fullPath);
    if (st.isDirectory()) {
      results.push(...collectTsFiles(fullPath));
    } else if (entry.endsWith('.ts') || entry.endsWith('.tsx')) {
      results.push(fullPath);
    }
  }
  return results;
}

function makeDeferred<T>() {
  let resolvePromise!: (val: T) => void;
  const promise = new Promise<T>((res) => {
    resolvePromise = res;
  });
  return { promise, resolve: resolvePromise };
}

describe('Overhaul Regressions', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    resetLocaleCache();
  });

  it('has zero inline Record<LanguageCode> or inline tr: translation maps under components/', () => {
    const files = collectTsFiles(COMPONENTS_DIR);
    expect(files.length).toBeGreaterThan(10);

    const violations: string[] = [];
    for (const file of files) {
      const content = readFileSync(file, 'utf8');
      if (/Record<\s*LanguageCode\b/.test(content) || /\btr:\s*['"]/.test(content)) {
        violations.push(file);
      }
    }

    expect(violations).toEqual([]);
  });

  it('wires PrivacySecuritySection filter list toggles and custom URLs through IPC instead of localStorage placebo', async () => {
    const base = createPreviewFallbackAPI();
    const setFilterListEnabled = vi.fn().mockResolvedValue({ ok: true });
    const addCustomFilterUrl = vi.fn().mockResolvedValue({ ok: true });
    const removeCustomFilterUrl = vi.fn().mockResolvedValue({ ok: true });
    const getFilterLists = vi.fn().mockResolvedValue({
      totalRules: 1200,
      lastUpdatedAt: 1700000000000,
      lists: [
        {
          id: 'easylist',
          name: 'EasyList',
          url: 'https://easylist.to/easylist/easylist.txt',
          enabled: true,
          ruleCount: 1000,
          category: 'ads',
        },
      ],
      customUrls: ['https://filters.example.com/list.txt'],
    });
    const api: AetherAPI = {
      ...base,
      security: {
        ...base.security,
        getFilterLists,
        setFilterListEnabled,
        addCustomFilterUrl,
        removeCustomFilterUrl,
      },
    };
    const settings = {
      ...DEFAULT_SETTINGS,
      language: 'en' as const,
      shield: {
        ...DEFAULT_SETTINGS.shield,
        disabledFilterLists: [],
        customFilterUrls: ['https://filters.example.com/list.txt'],
      },
    };

    const setItemSpy = vi.spyOn(Storage.prototype, 'setItem');
    await act(async () => {
      render(
        React.createElement(
          ApiContext.Provider,
          { value: api },
          React.createElement(
            SettingsCoreContext.Provider,
            {
              value: {
                settings,
                accentId: 'cobalt',
                setAccentId: vi.fn(),
                customAccentHex: '',
                setCustomAccentHex: vi.fn(),
                hydrated: true,
              },
            },
            React.createElement(
              ToastActionsContext.Provider,
              { value: { showToast: vi.fn(), dismissToast: vi.fn() } },
              React.createElement(
                PermissionPromptContext.Provider,
                { value: { currentPrompt: null, toggleForgetfulDomain: vi.fn() } as never },
                React.createElement(
                  TunnelContext.Provider,
                  {
                    value: {
                      tunnelStatus: DEFAULT_TUNNEL_STATUS,
                      tunnelConfig: DEFAULT_TUNNEL_CONFIG,
                      tunnelTesting: false,
                      lastTestResult: null,
                      setTunnelMode: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
                      quickToggleTunnel: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
                      updateTunnelConfig: vi.fn(async () => DEFAULT_TUNNEL_STATUS),
                      newTorCircuit: vi.fn(async () => true),
                      testTunnelConnection: vi.fn(async () => ({
                        ok: true,
                        mode: 'off' as const,
                        dohOk: true,
                        message: '',
                      })),
                    },
                  },
                  React.createElement(
                    OverlayCoreContext.Provider,
                    { value: { activePopover: 'none', setActivePopover: vi.fn(), openGlance: vi.fn() } as never },
                    React.createElement(
                      I18nProvider,
                      null,
                      React.createElement(PrivacySecuritySection)
                    )
                  )
                )
              )
            )
          )
        )
      );
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(screen.getByText('EasyList')).toBeTruthy();
    });

    const filterSwitch = screen.getByRole('switch', { name: 'EasyList' });
    await act(async () => {
      fireEvent.click(filterSwitch);
    });
    await waitFor(() => {
      expect(setFilterListEnabled).toHaveBeenCalledWith('easylist', false);
    });

    const customUrlInput = screen.getByPlaceholderText(
      translateCached('en', 'filters.customListPlaceholder')
    );
    fireEvent.change(customUrlInput, {
      target: { value: 'https://filters.example.org/extra.txt' },
    });
    await act(async () => {
      fireEvent.submit(customUrlInput.closest('form')!);
    });
    await waitFor(() => {
      expect(addCustomFilterUrl).toHaveBeenCalledWith('https://filters.example.org/extra.txt');
    });

    const removeBtn = screen.getByRole('button', {
      name: `${translateCached('en', 'common.delete')} https://filters.example.com/list.txt`,
    });
    await act(async () => {
      fireEvent.click(removeBtn);
    });
    await waitFor(() => {
      expect(removeCustomFilterUrl).toHaveBeenCalledWith('https://filters.example.com/list.txt');
    });

    const lsFilterWrites = setItemSpy.mock.calls.filter(([k]) => /filter/i.test(String(k)));
    expect(lsFilterWrites).toEqual([]);
  });

  it('exports TabGroupContextMenu exclusively from its dedicated module (not TabContextMenu)', () => {
    expect(typeof TabGroupContextMenu).toBe('function');
    expect('TabGroupContextMenu' in TabContextMenuMod).toBe(false);
  });

  it('renders UpdateBanner and PermissionPromptBanner as persistent cutouts without focus stealing', async () => {
    const api = createPreviewFallbackAPI();
    const prompt: PermissionPromptPayload = {
      requestId: 'req-cutout-1',
      tabId: 'tab-1',
      origin: 'https://example.com',
      permission: 'camera',
    };
    const updateState: AppUpdateState = {
      ...DEFAULT_APP_UPDATE_STATE,
      status: 'available',
      latestVersion: '9.9.9',
    };

    const { container } = render(
      React.createElement(
        ApiContext.Provider,
        { value: api },
        React.createElement(
          SettingsCoreContext.Provider,
          {
            value: {
              settings: { ...DEFAULT_SETTINGS, language: 'en' },
              accentId: 'cobalt',
              setAccentId: vi.fn(),
              customAccentHex: '',
              setCustomAccentHex: vi.fn(),
              hydrated: true,
            },
          },
          React.createElement(
            OverlayCoreContext.Provider,
            { value: { zenMode: false, activePopover: 'none' } as never },
            React.createElement(
              AppUpdateContext.Provider,
              {
                value: {
                  updateState,
                  checkForUpdates: async () => updateState,
                  downloadUpdate: async () => updateState,
                  installAndRestart: async () => true,
                  bannerDismissed: false,
                  dismissBanner: vi.fn(),
                },
              },
              React.createElement(
                PermissionPromptContext.Provider,
                {
                  value: {
                    currentPrompt: prompt,
                    respondPermission: vi.fn(),
                    toggleForgetfulDomain: vi.fn(),
                  } as never,
                },
                React.createElement(
                  I18nProvider,
                  null,
                  React.createElement(UpdateBanner),
                  React.createElement(PermissionPromptBanner)
                )
              )
            )
          )
        )
      )
    );

    const persistentBanners = Array.from(
      container.querySelectorAll('[data-aether-cutout-persistent="true"]')
    );
    expect(persistentBanners).toHaveLength(2);
    for (const el of persistentBanners) {
      expect(el.getAttribute('data-cutout-interactive')).toBeNull();
    }
    expect(container.querySelector('[data-cutout-interactive="true"]')).toBeNull();
  });

  it('allows only CHROME_CSP-compatible image schemes in isSafeChromeImageSrc', () => {
    expect(isSafeChromeImageSrc('data:image/png;base64,iVBORw0KGgo=')).toBe(true);
    expect(isSafeChromeImageSrc('  data:image/svg+xml;utf8,<svg></svg>  ')).toBe(true);
    expect(isSafeChromeImageSrc('blob:http://127.0.0.1:5173/abc-123')).toBe(true);
    expect(isSafeChromeImageSrc('aether://favicon/example.com')).toBe(true);
    expect(isSafeChromeImageSrc('/assets/icon.png')).toBe(true);

    expect(isSafeChromeImageSrc('https://example.com/favicon.ico')).toBe(false);
    expect(isSafeChromeImageSrc('http://example.com/favicon.ico')).toBe(false);
    expect(isSafeChromeImageSrc('javascript:alert(1)')).toBe(false);
    expect(isSafeChromeImageSrc('data:text/html,<script>alert(1)</script>')).toBe(false);
    expect(isSafeChromeImageSrc('')).toBe(false);
    expect(isSafeChromeImageSrc(null)).toBe(false);
    expect(isSafeChromeImageSrc(undefined)).toBe(false);
  });

  it('registers push listeners before initial fetch and prevents stale snapshots from overwriting pushed state', async () => {
    const order: string[] = [];
    const deferredUpdate = makeDeferred<AppUpdateState>();
    const deferredTunnel = makeDeferred<TunnelStatus>();
    let emitUpdate: ((s: AppUpdateState) => void) | null = null;
    let emitTunnel: ((s: TunnelStatus) => void) | null = null;

    const base = createPreviewFallbackAPI();
    const api: AetherAPI = {
      ...base,
      on: {
        ...base.on,
        appUpdateState: (cb) => {
          order.push('on.appUpdateState');
          emitUpdate = cb;
          return () => {
            emitUpdate = null;
          };
        },
        tunnelStatusChanged: (cb) => {
          order.push('on.tunnelStatusChanged');
          emitTunnel = cb;
          return () => {
            emitTunnel = null;
          };
        },
      },
      updater: {
        ...base.updater,
        getState: () => {
          order.push('updater.getState');
          return deferredUpdate.promise;
        },
      },
      tunnel: {
        ...base.tunnel,
        getStatus: () => {
          order.push('tunnel.getStatus');
          return deferredTunnel.promise;
        },
      },
    };

    const Probe: React.FC = () => {
      const upd = React.useContext(AppUpdateContext);
      const tun = React.useContext(TunnelContext);
      return React.createElement(
        'div',
        null,
        React.createElement('span', { 'data-testid': 'upd-ver' }, upd?.updateState.latestVersion ?? 'none'),
        React.createElement('span', { 'data-testid': 'tun-mode' }, tun?.tunnelStatus.mode ?? 'none')
      );
    };

    render(
      React.createElement(
        ApiContext.Provider,
        { value: api },
        React.createElement(AppUpdateProvider, {
          api,
          children: React.createElement(TunnelProvider, {
            api,
            children: React.createElement(Probe),
          }),
        })
      )
    );

    expect(order.indexOf('on.appUpdateState')).toBeGreaterThan(-1);
    expect(order.indexOf('updater.getState')).toBeGreaterThan(order.indexOf('on.appUpdateState'));
    expect(order.indexOf('on.tunnelStatusChanged')).toBeGreaterThan(-1);
    expect(order.indexOf('tunnel.getStatus')).toBeGreaterThan(order.indexOf('on.tunnelStatusChanged'));

    // Push live events BEFORE initial snapshots resolve
    await act(async () => {
      emitUpdate?.({ ...DEFAULT_APP_UPDATE_STATE, status: 'available', latestVersion: '5.0.0' });
      emitTunnel?.({ ...DEFAULT_TUNNEL_STATUS, mode: 'tor', state: 'connected' });
    });
    expect(screen.getByTestId('upd-ver').textContent).toBe('5.0.0');
    expect(screen.getByTestId('tun-mode').textContent).toBe('tor');

    // Late stale snapshots must NOT clobber pushed live state
    await act(async () => {
      deferredUpdate.resolve({ ...DEFAULT_APP_UPDATE_STATE, status: 'idle', latestVersion: '4.0.0' });
      deferredTunnel.resolve({ ...DEFAULT_TUNNEL_STATUS, mode: 'off', state: 'off' });
      await Promise.resolve();
    });
    expect(screen.getByTestId('upd-ver').textContent).toBe('5.0.0');
    expect(screen.getByTestId('tun-mode').textContent).toBe('tor');
  });

  it('guards against full-viewport cutout scrims in Rust cutout enforcement contract', () => {
    const cutoutsSrc = readSourceOrDir(
      join(ROOT, 'crates', 'aether-app', 'src', 'webview2_hooks', 'cutouts.rs')
    );
    expect(cutoutsSrc).toContain('is_full_viewport_cutout');
  });
});
