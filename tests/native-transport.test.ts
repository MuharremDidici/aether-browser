import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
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
            } else if (parsed.channel === IPC_INVOKE.SESSIONS_SAVE) {
              mock.dispatchMessage({
                t: 'res',
                id: parsed.id,
                ok: true,
                p: { id: 'sess-1', name: 'Work', createdAt: 1, tabs: [] },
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

    // sessions.save forwards fallbackTabs alongside name
    await api.sessions.save('Work', [{ url: 'https://aether.dev', title: 'Aether' }]);
    const sessCall = sent.find((m) => m.channel === IPC_INVOKE.SESSIONS_SAVE);
    expect(sessCall?.args).toEqual(['Work', [{ url: 'https://aether.dev', title: 'Aether' }]]);
  });

  it('delivers push events via PostWebMessageAsJson envelopes (object + JSON string) and ignores malformed data', () => {
    const mock = createMockWebViewWindow();
    const api = createNativeRustAPI({ postMessage: () => {} }, mock.win);

    const prompts: PermissionPromptPayload[] = [];
    const unsub = api.on.permissionPrompt((payload) => prompts.push(payload));

    const debugSpy = vi.spyOn(console, 'debug').mockImplementation(() => {});
    try {
      // Ignored malformed / unrelated payloads
      mock.dispatchMessage('not-valid-json{');
      mock.dispatchMessage(null);
      mock.dispatchMessage({ t: 'unknown', ch: IPC_EVENTS.PERMISSION_PROMPT });
    } finally {
      debugSpy.mockRestore();
    }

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

describe('Wave 2 IPC channels, previewFallback & workspace overrides', () => {
  afterEach(() => {
    resetAetherAPICache();
  });

  it('forwards downloads.delete, history.deleteDomain/deleteBatch, vault.changeMasterPassword, and workspace theme/accent overrides over native IPC', async () => {
    const mock = createMockWebViewWindow();
    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];

    const api = createNativeRustAPI(
      {
        postMessage(raw: string) {
          const parsed = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          sent.push(parsed);
          queueMicrotask(() => {
            if (parsed.channel === IPC_INVOKE.DOWNLOADS_DELETE) {
              mock.dispatchMessage({ t: 'res', id: parsed.id, ok: true, p: true });
            } else if (
              parsed.channel === IPC_INVOKE.HISTORY_DELETE_DOMAIN ||
              parsed.channel === IPC_INVOKE.HISTORY_DELETE_BATCH
            ) {
              mock.dispatchMessage({ t: 'res', id: parsed.id, ok: true, p: 3 });
            } else if (parsed.channel === IPC_INVOKE.VAULT_CHANGE_MASTER_PASSWORD) {
              mock.dispatchMessage({ t: 'res', id: parsed.id, ok: true, p: { ok: true } });
            } else if (parsed.channel === IPC_INVOKE.WORKSPACE_CREATE) {
              mock.dispatchMessage({
                t: 'res',
                id: parsed.id,
                ok: true,
                p: {
                  id: 'ws-custom',
                  name: 'Focus',
                  icon: 'layers',
                  color: 'emerald',
                  partition: 'persist:ws-custom',
                  isPrivate: false,
                  themeOverride: 'nord',
                  accentOverride: 'emerald',
                },
              });
            } else {
              mock.dispatchMessage({ t: 'res', id: parsed.id, ok: true, p: null });
            }
          });
        },
      },
      mock.win
    );

    expect(await api.downloads.delete('dl-1')).toBe(true);
    expect(sent.find((m) => m.channel === IPC_INVOKE.DOWNLOADS_DELETE)?.args).toEqual(['dl-1']);

    expect(await api.history.deleteDomain('example.com')).toBe(3);
    expect(sent.find((m) => m.channel === IPC_INVOKE.HISTORY_DELETE_DOMAIN)?.args).toEqual([
      'example.com',
    ]);

    expect(await api.history.deleteBatch(['h-1', 'h-2'])).toBe(3);
    expect(sent.find((m) => m.channel === IPC_INVOKE.HISTORY_DELETE_BATCH)?.args).toEqual([
      ['h-1', 'h-2'],
    ]);

    expect(await api.vault.changeMasterPassword('OldPass!123', 'NewPass!4567')).toEqual({
      ok: true,
    });
    expect(sent.find((m) => m.channel === IPC_INVOKE.VAULT_CHANGE_MASTER_PASSWORD)?.args).toEqual([
      'OldPass!123',
      'NewPass!4567',
    ]);

    const createdWs = await api.workspaces.create(
      'Focus',
      'layers',
      'emerald',
      false,
      false,
      'nord',
      'emerald'
    );
    expect(createdWs.themeOverride).toBe('nord');
    expect(sent.find((m) => m.channel === IPC_INVOKE.WORKSPACE_CREATE)?.args).toEqual([
      'Focus',
      'layers',
      'emerald',
      false,
      false,
      'nord',
      'emerald',
    ]);
  });

  it('implements Wave 2 delete, master password rotation, and workspace overrides in previewFallback', async () => {
    const api = createPreviewFallbackAPI();

    // Workspace theme/accent override create + update + clear
    const ws = await api.workspaces.create(
      'Studio',
      'layers',
      'violet',
      false,
      false,
      'rose-pine',
      'rose'
    );
    expect(ws.themeOverride).toBe('rose-pine');
    expect(ws.accentOverride).toBe('rose');
    const updatedWs = await api.workspaces.update(ws.id, {
      themeOverride: '',
      accentOverride: 'cyan',
    });
    expect(updatedWs?.themeOverride).toBeUndefined();
    expect(updatedWs?.accentOverride).toBe('cyan');

    // History deleteDomain & deleteBatch
    expect(await api.history.deleteDomain('github.com')).toBe(1);
    expect(await api.history.query()).toEqual([]);
    expect(await api.history.deleteBatch(['missing'])).toBe(0);

    // Downloads delete
    expect(await api.downloads.delete('non-existent')).toBe(false);

    // Vault master password rotation
    expect(await api.vault.changeMasterPassword('anything', 'NewMaster!234')).toEqual({
      ok: false,
      error: 'Vault is not initialized',
    });
    await api.vault.setup('OldMaster!234');
    expect(await api.vault.changeMasterPassword('WrongPass!123', 'NewMaster!234')).toMatchObject({
      ok: false,
    });
    expect(await api.vault.changeMasterPassword('OldMaster!234', 'short')).toMatchObject({
      ok: false,
    });
    expect(await api.vault.changeMasterPassword('OldMaster!234', 'NewMaster!234')).toEqual({
      ok: true,
    });
    await api.vault.lock();
    expect(await api.vault.unlock('OldMaster!234')).toBe(false);
    expect(await api.vault.unlock('NewMaster!234')).toBe(true);
  });

  it('falls back to navigator.clipboard.writeText when tab:copy-clean-url returns ok:false and wires native clipboard IPC', async () => {
    const origNavigator = globalThis.navigator;
    const writeText = vi.fn(async (_txt: string) => {});
    Object.defineProperty(globalThis, 'navigator', {
      value: { clipboard: { writeText } },
      configurable: true,
    });

    try {
      const mock = createMockWebViewWindow();
      const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];
      let copyCleanOk = false;

      const api = createNativeRustAPI(
        {
          postMessage(raw: string) {
            const parsed = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
            sent.push(parsed);
            queueMicrotask(() => {
              if (parsed.channel === IPC_INVOKE.TAB_COPY_CLEAN_URL) {
                mock.dispatchMessage({
                  t: 'res',
                  id: parsed.id,
                  ok: true,
                  p: { ok: copyCleanOk, url: 'https://example.com/item?id=42' },
                });
              } else if (parsed.channel === IPC_INVOKE.CLIPBOARD_WRITE_SENSITIVE) {
                mock.dispatchMessage({ t: 'res', id: parsed.id, ok: true, p: { ok: true } });
              } else if (parsed.channel === IPC_INVOKE.CLIPBOARD_CLEAR_IF_MATCHES) {
                mock.dispatchMessage({ t: 'res', id: parsed.id, ok: true, p: { cleared: true } });
              } else {
                mock.dispatchMessage({ t: 'res', id: parsed.id, ok: true, p: null });
              }
            });
          },
        },
        mock.win
      );

      // 1. Rust returns { ok: false, url } -> falls back to navigator.clipboard.writeText
      const cleanFallback = await api.tabs.copyCleanUrl(
        'tab-1',
        'https://example.com/item?id=42&UTM_SOURCE=newsletter&FBCLID=fb1'
      );
      expect(cleanFallback).toBe('https://example.com/item?id=42');
      expect(writeText).toHaveBeenCalledTimes(1);
      expect(writeText).toHaveBeenCalledWith('https://example.com/item?id=42');

      // 2. If fallback clipboard write also fails, reject rather than returning clean URL
      writeText.mockRejectedValueOnce(new Error('Document not focused'));
      await expect(
        api.tabs.copyCleanUrl('tab-1', 'https://example.com/item?id=42&GCLID=gc1')
      ).rejects.toThrow('Document not focused');

      // 3. Rust returns { ok: true, url } -> returns directly without DOM clipboard write
      copyCleanOk = true;
      const cleanNative = await api.tabs.copyCleanUrl('tab-1', 'https://example.com/item?id=42');
      expect(cleanNative).toBe('https://example.com/item?id=42');
      expect(writeText).toHaveBeenCalledTimes(2);

      // 4. Native sensitive clipboard IPC methods
      expect(await api.clipboard?.writeSensitive('pw-123')).toBe(true);
      expect(
        sent.find((m) => m.channel === IPC_INVOKE.CLIPBOARD_WRITE_SENSITIVE)?.args
      ).toEqual(['pw-123']);

      expect(await api.clipboard?.clearIfMatches('pw-123')).toBe(true);
      expect(
        sent.find((m) => m.channel === IPC_INVOKE.CLIPBOARD_CLEAR_IF_MATCHES)?.args
      ).toEqual(['pw-123']);
    } finally {
      Object.defineProperty(globalThis, 'navigator', { value: origNavigator, configurable: true });
    }
  });
});
