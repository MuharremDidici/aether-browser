import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it } from 'vitest';
import {
  DEFAULT_BOOST_CONFIG,
  compileBoostCss,
  isBoostActive,
  normalizeBoostConfig,
} from '../src/renderer/src/services/boostUtils';
import {
  createNativeRustAPI,
  type NativeIpcWindow,
  type WebViewMessageListenerEvent,
} from '../src/renderer/src/services/nativeTransport';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { BrowserProvider, usePermissionPrompt } from '../src/renderer/src/store/useBrowserStore';
import { IPC_EVENTS, IPC_INVOKE } from '../src/shared/ipc';
import type { PermissionPromptPayload } from '../src/shared/security-types';

function createMockWebViewWindow() {
  const listeners = new Set<(event: WebViewMessageListenerEvent) => void>();
  let addCount = 0;
  let removeCount = 0;

  const win: NativeIpcWindow = {
    chrome: {
      webview: {
        addEventListener(type, listener) {
          if (type === 'message') {
            addCount++;
            listeners.add(listener);
          }
        },
        removeEventListener(type, listener) {
          if (type === 'message') {
            removeCount++;
            listeners.delete(listener);
          }
        },
      },
    },
  };

  return {
    win,
    dispatchMessage(data: unknown) {
      for (const listener of listeners) {
        listener({ data });
      }
    },
    getListenerCount: () => listeners.size,
    getCounts: () => ({ addCount, removeCount }),
  };
}

describe('boostUtils module', () => {
  it('compiles, checks activity, and normalizes boost configs directly', () => {
    expect(isBoostActive(null)).toBe(false);
    expect(isBoostActive(DEFAULT_BOOST_CONFIG)).toBe(false);
    expect(isBoostActive({ ...DEFAULT_BOOST_CONFIG, grayscale: true })).toBe(true);

    const normalized = normalizeBoostConfig('https://docs.example', {
      grayscale: true,
      hideImages: true,
      fontScale: 115,
    });
    expect(normalized.host).toBe('https://docs.example');
    expect(normalized.readerTint).toBe('grayscale');

    const css = compileBoostCss(normalized);
    expect(css).toContain('grayscale(1)');
    expect(css).toContain('font-size: 115% !important');
    expect(css).toContain('opacity: 0.04 !important');
  });
});

describe('nativeTransport PostWebMessageAsJson envelopes & Phase 3 IPC', () => {
  afterEach(() => {
    resetAetherAPICache();
  });

  it('resolves and rejects RPC calls via chrome.webview message event with parsed object and JSON string payloads', async () => {
    const mock = createMockWebViewWindow();
    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];

    const api = createNativeRustAPI(
      {
        postMessage(raw: string) {
          const parsed = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          sent.push(parsed);
          queueMicrotask(() => {
            if (parsed.channel === IPC_INVOKE.DIALOG_PICK_FOLDER) {
              // Parsed JS object (as delivered by WebView2 PostWebMessageAsJson)
              mock.dispatchMessage({
                t: 'res',
                id: parsed.id,
                ok: true,
                p: { canceled: false, path: 'C:\\Users\\Aether\\Downloads' },
              });
            } else if (parsed.channel === IPC_INVOKE.SECURITY_TOGGLE_FORGETFUL_DOMAIN) {
              // JSON string payload
              mock.dispatchMessage(
                JSON.stringify({
                  t: 'res',
                  id: parsed.id,
                  ok: true,
                  p: {
                    domain: 'tracker.example',
                    enabled: true,
                    forgetfulDomains: ['tracker.example'],
                  },
                })
              );
            } else if (parsed.channel === IPC_INVOKE.SECURITY_RESPOND_PERMISSION_PROMPT) {
              mock.dispatchMessage({
                t: 'res',
                id: parsed.id,
                ok: true,
                p: { ok: true },
              });
            } else if (parsed.channel === IPC_INVOKE.VAULT_UNLOCK) {
              mock.dispatchMessage({
                t: 'res',
                id: parsed.id,
                ok: false,
                p: { message: 'Locked out' },
              });
            }
          });
        },
      },
      mock.win
    );

    const folder = await api.dialog.pickFolder('C:\\Users\\Aether');
    expect(folder).toEqual({ canceled: false, path: 'C:\\Users\\Aether\\Downloads' });
    expect(sent.find((m) => m.channel === IPC_INVOKE.DIALOG_PICK_FOLDER)?.args[0]).toEqual({
      initialDir: 'C:\\Users\\Aether',
    });

    const toggle = await api.security.toggleForgetfulDomain('tracker.example');
    expect(toggle).toEqual({
      domain: 'tracker.example',
      enabled: true,
      forgetfulDomains: ['tracker.example'],
    });
    expect(
      sent.find((m) => m.channel === IPC_INVOKE.SECURITY_TOGGLE_FORGETFUL_DOMAIN)?.args[0]
    ).toBe('tracker.example');

    const permRes = await api.security.respondPermissionPrompt({
      requestId: 'req-1',
      origin: 'https://meet.example',
      permission: 'camera',
      decision: 'allow',
      remember: true,
    });
    expect(permRes).toEqual({ ok: true });
    expect(
      sent.find((m) => m.channel === IPC_INVOKE.SECURITY_RESPOND_PERMISSION_PROMPT)?.args[0]
    ).toEqual({
      requestId: 'req-1',
      origin: 'https://meet.example',
      permission: 'camera',
      decision: 'allow',
      remember: true,
    });

    await expect(api.vault.unlock('bad')).rejects.toThrow('Locked out');
  });

  it('delivers push events via PostWebMessageAsJson envelopes (object + JSON string) and ignores malformed data', () => {
    const mock = createMockWebViewWindow();
    const api = createNativeRustAPI({ postMessage: () => {} }, mock.win);

    const prompts: PermissionPromptPayload[] = [];
    const unsub = api.on.permissionPrompt((payload) => prompts.push(payload));

    // Ignored malformed / unrelated payloads
    mock.dispatchMessage('not-valid-json{');
    mock.dispatchMessage(null);
    mock.dispatchMessage({ t: 'unknown', ch: IPC_EVENTS.PERMISSION_PROMPT });

    // Object envelope
    mock.dispatchMessage({
      t: 'ev',
      ch: IPC_EVENTS.PERMISSION_PROMPT,
      p: {
        requestId: 'perm-1',
        tabId: 'tab-1',
        origin: 'https://maps.example',
        permission: 'geolocation',
      },
    });

    // JSON string envelope
    mock.dispatchMessage(
      JSON.stringify({
        t: 'ev',
        ch: IPC_EVENTS.PERMISSION_PROMPT,
        p: {
          requestId: 'perm-2',
          tabId: 'tab-2',
          origin: 'https://cam.example',
          permission: 'camera',
        },
      })
    );

    unsub();

    // Legacy fallback continues to work
    const statuses: string[] = [];
    api.on.statusBarText((p) => statuses.push(p.text));
    mock.win.__aetherEmit?.(IPC_EVENTS.STATUS_BAR_TEXT, { text: 'https://legacy.example' });

    expect(prompts).toEqual([
      {
        requestId: 'perm-1',
        tabId: 'tab-1',
        origin: 'https://maps.example',
        permission: 'geolocation',
      },
      {
        requestId: 'perm-2',
        tabId: 'tab-2',
        origin: 'https://cam.example',
        permission: 'camera',
      },
    ]);
    expect(statuses).toEqual(['https://legacy.example']);
  });

  it('detaches previous chrome.webview listener when re-initialized on the same window', () => {
    const mock = createMockWebViewWindow();
    createNativeRustAPI({ postMessage: () => {} }, mock.win);
    createNativeRustAPI({ postMessage: () => {} }, mock.win);

    expect(mock.getListenerCount()).toBe(1);
    expect(mock.getCounts()).toEqual({ addCount: 2, removeCount: 1 });
  });
});

describe('previewFallback Phase 3 APIs', () => {
  it('supports dialog.pickFolder, security.toggleForgetfulDomain, and security.respondPermissionPrompt', async () => {
    const api = createPreviewFallbackAPI();

    expect(await api.dialog.pickFolder('C:\\Temp')).toEqual({ canceled: true });

    const settingsUpdates: Array<string[] | undefined> = [];
    const unsub = api.on.settingsUpdated((s) => {
      settingsUpdates.push(s.shield.forgetfulDomains);
    });

    const added = await api.security.toggleForgetfulDomain('https://Social.Example/feed');
    expect(added).toEqual({
      domain: 'social.example',
      enabled: true,
      forgetfulDomains: ['social.example'],
    });

    const removed = await api.security.toggleForgetfulDomain('social.example');
    expect(removed).toEqual({
      domain: 'social.example',
      enabled: false,
      forgetfulDomains: [],
    });
    expect(settingsUpdates).toEqual([['social.example'], []]);
    unsub();

    // Non-remembered prompt response does not persist
    expect(
      await api.security.respondPermissionPrompt({
        requestId: 'req-temp',
        origin: 'https://temp.example',
        permission: 'notifications',
        decision: 'allow',
        remember: false,
      })
    ).toEqual({ ok: true });
    expect(await api.security.getPermissions('https://temp.example')).toEqual([]);

    // Remembered prompt response persists site permission
    expect(
      await api.security.respondPermissionPrompt({
        requestId: 'req-perm',
        origin: 'https://meet.example',
        permission: 'microphone',
        decision: 'allow',
        remember: true,
      })
    ).toEqual({ ok: true });
    const perms = await api.security.getPermissions('https://meet.example');
    expect(perms).toHaveLength(1);
    expect(perms[0]).toMatchObject({
      origin: 'https://meet.example',
      permission: 'microphone',
      decision: 'allow',
    });
  });
});

describe('PermissionPromptContext & usePermissionPrompt hook', () => {
  afterEach(() => {
    resetAetherAPICache();
  });

  it('throws outside BrowserProvider and exposes expected isolated state/actions inside BrowserProvider', () => {
    function Probe() {
      const ctx = usePermissionPrompt();
      return React.createElement('span', {
        'data-pending': String(ctx.pendingCount),
        'data-current': String(ctx.currentPrompt),
        'data-has-respond': String(typeof ctx.respondPermissionPrompt === 'function'),
        'data-has-dismiss': String(typeof ctx.dismissPermissionPrompt === 'function'),
        'data-has-toggle': String(typeof ctx.toggleForgetfulDomain === 'function'),
      });
    }

    expect(() => renderToStaticMarkup(React.createElement(Probe))).toThrow(
      'usePermissionPrompt must be used inside BrowserProvider'
    );

    const html = renderToStaticMarkup(
      React.createElement(BrowserProvider, null, React.createElement(Probe))
    );
    expect(html).toContain('data-pending="0"');
    expect(html).toContain('data-current="null"');
    expect(html).toContain('data-has-respond="true"');
    expect(html).toContain('data-has-dismiss="true"');
    expect(html).toContain('data-has-toggle="true"');
  });
});
