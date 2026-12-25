import fs from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { KEYBOARD_SHORTCUTS } from '../src/shared/constants';
import {
  DEFAULT_SHORTCUT_BINDINGS,
  eventToKeyCombo,
} from '../src/shared/shortcuts';
import {
  DEFAULT_BOOST_CONFIG,
  compileBoostCss,
  normalizeBoostConfig,
} from '../src/renderer/src/services/boostUtils';
import {
  createNativeRustAPI,
  stripTrackingParamsLocal,
  type NativeIpcWindow,
} from '../src/renderer/src/services/nativeTransport';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import { getTabIslandKey } from '../src/renderer/src/store/tabIslands';
import {
  clipboardAutoClear,
  registerNativeClipboardBridge,
  scheduleClipboardAutoClear,
} from '../src/renderer/src/utils/clipboard';
import { cancelClipboardAutoClear } from './helpers/clipboard';
import {
  formatDate,
  formatDateTime,
  formatNumber,
  formatRelativeTime,
  formatTime,
  getHostname,
  hasUnsafeUrlScheme,
  isInternalUrl,
  isSafeChromeImageSrc,
  isSafeNavigationUrl,
} from '../src/renderer/src/utils/format';
import { parseNotesPayload } from '../src/renderer/src/utils/notesUtils';
import { loadLocale, translateCached } from '../src/renderer/src/i18n/localeCache';

const REPO_ROOT = path.resolve(__dirname, '..');

describe('Frontend Core Security Hardening', () => {
  it('blocks unsafe URL schemes and obfuscated variants while allowing safe navigation URLs', () => {
    expect(hasUnsafeUrlScheme('javascript:alert(1)')).toBe(true);
    expect(hasUnsafeUrlScheme('  JaVaScRiPt:alert(1)')).toBe(true);
    expect(hasUnsafeUrlScheme('java\tscript:alert(1)')).toBe(true);
    expect(hasUnsafeUrlScheme('vbscript:msgbox(1)')).toBe(true);
    expect(hasUnsafeUrlScheme('data:text/html,<script>alert(1)</script>')).toBe(true);
    expect(hasUnsafeUrlScheme('file:///C:/Windows/win.ini')).toBe(true);
    expect(hasUnsafeUrlScheme('view-source:javascript:alert(1)')).toBe(true);

    expect(isSafeNavigationUrl('https://aether.dev/docs')).toBe(true);
    expect(isSafeNavigationUrl('http://localhost:5173')).toBe(true);
    expect(isSafeNavigationUrl('aether://newtab')).toBe(true);
    expect(isSafeNavigationUrl('about:blank')).toBe(true);
    expect(isSafeNavigationUrl('view-source:https://example.com')).toBe(true);

    expect(isSafeNavigationUrl('javascript:alert(1)')).toBe(false);
    expect(isSafeNavigationUrl('vbscript:msgbox(1)')).toBe(false);
    expect(isSafeNavigationUrl('data:text/html,<h1>x</h1>')).toBe(false);
    expect(isSafeNavigationUrl('about:config')).toBe(false);
    expect(isSafeNavigationUrl('https://aether.dev/\nfoo')).toBe(false);
  });

  it('rejects protocol-relative URLs and control characters in isSafeChromeImageSrc', () => {
    expect(isSafeChromeImageSrc('//evil.com/tracker.png')).toBe(false);
    expect(isSafeChromeImageSrc('/\\evil.com/tracker.png')).toBe(false);
    expect(isSafeChromeImageSrc('data:image/png\n;base64,AA==')).toBe(false);
    expect(isSafeChromeImageSrc('/assets/logo.png')).toBe(true);
    expect(isSafeChromeImageSrc('aether://favicon/github.com')).toBe(true);
  });

  it('strips tracking parameters case-insensitively and rejects unsafe URLs in stripTrackingParamsLocal', () => {
    expect(stripTrackingParamsLocal('javascript:alert(1)')).toBe('');
    expect(stripTrackingParamsLocal('java\tscript:alert(1)')).toBe('');
    const cleaned = stripTrackingParamsLocal(
      'https://example.com/?a=1&utm_id=99&UTM_SOURCE=mail&FBCLID=fb123&GCLID=gc456&yclid=abc&_hsenc=xyz&b=2'
    );
    const parsed = new URL(cleaned);
    expect(parsed.searchParams.get('a')).toBe('1');
    expect(parsed.searchParams.get('b')).toBe('2');
    expect(parsed.searchParams.get('utm_id')).toBeNull();
    expect(parsed.searchParams.get('UTM_SOURCE')).toBeNull();
    expect(parsed.searchParams.get('FBCLID')).toBeNull();
    expect(parsed.searchParams.get('GCLID')).toBeNull();
    expect(parsed.searchParams.get('yclid')).toBeNull();
    expect(parsed.searchParams.get('_hsenc')).toBeNull();
  });

  it('hardens previewFallback against unsafe URLs, HTML export XSS, and unauthenticated vault access', async () => {
    const api = createPreviewFallbackAPI();

    // Unsafe URLs must never become navigable tab URLs
    const jsTab = await api.tabs.create({ url: 'javascript:alert(1)' });
    expect(jsTab.url).toBe('aether://newtab');
    const dataTab = await api.tabs.create({ url: 'data:text/html,<script>alert(1)</script>' });
    expect(dataTab.url).toBe('aether://newtab');
    await api.tabs.navigate(jsTab.id, 'vbscript:msgbox(1)');
    const snap = await api.app.getSnapshot();
    expect(snap.tabs.find((t) => t.id === jsTab.id)?.url).toBe('aether://newtab');

    // Bookmarks & reading list reject unsafe schemes and exportHtml escapes HTML
    await expect(
      api.bookmarks.add({ title: 'XSS', url: 'javascript:alert(1)', folder: 'Bar' })
    ).rejects.toThrow('Unsafe bookmark URL scheme');
    await expect(
      api.readingList.add({ title: 'XSS', url: 'data:text/html,hi' })
    ).rejects.toThrow('Unsafe reading list URL scheme');

    await api.bookmarks.add({
      title: '<script>alert("xss")</script>',
      url: 'https://example.com/?q="onmouseover="alert(1)',
      folder: 'Bar',
    });
    const html = await api.bookmarks.exportHtml();
    expect(html).not.toContain('<script>');
    expect(html).toContain('&lt;script&gt;alert(&quot;xss&quot;)&lt;/script&gt;');

    // Vault cannot be unlocked before setup or read while locked
    expect(await api.vault.unlock('anything')).toBe(false);
    expect(await api.vault.list()).toEqual([]);
    await api.vault.setup('MasterPass!23');
    const saved = await api.vault.save({
      title: 'Test',
      origin: 'https://example.com',
      username: 'alice',
      password: 'Secret!Password1',
    });
    await api.vault.lock();
    expect(await api.vault.list()).toEqual([]);
    expect(await api.vault.get(saved.id)).toBeNull();
  });

  it('clamps boost fontScale bounds and neutralizes style-breakout / legacy CSS vectors', () => {
    const normalizedHigh = normalizeBoostConfig('https://aether.dev', { fontScale: 99999 });
    expect(normalizedHigh.fontScale).toBe(300);

    const normalizedInf = normalizeBoostConfig('https://aether.dev', {
      fontScale: Number.POSITIVE_INFINITY,
    });
    expect(normalizedInf.fontScale).toBe(100);

    const css = compileBoostCss({
      ...DEFAULT_BOOST_CONFIG,
      fontScale: 9999,
      customCss: 'body { color: red; }</style><script>alert(1)</script> p { width: expression(alert(1)); }',
    });
    expect(css).toContain('font-size: 300% !important');
    expect(css).not.toContain('</style>');
    expect(css).not.toContain('expression(');
  });

  it('rejects prototype-polluting or duplicate note IDs and non-finite updatedAt in parseNotesPayload', () => {
    const malicious = JSON.stringify({
      __aetherNotesV2: true,
      activeId: '__proto__',
      notes: [
        { id: '__proto__', title: 'Bad', content: 'bad', updatedAt: 1 },
        { id: '', title: 'Empty', content: 'empty', updatedAt: 1 },
        { id: 'n-ok', title: 'Good', content: 'hello', updatedAt: Number.NaN },
        { id: 'n-ok', title: 'Dup', content: 'dup', updatedAt: 2 },
      ],
    });
    const parsed = parseNotesPayload(malicious);
    expect(parsed.notes).toHaveLength(1);
    expect(parsed.notes[0]?.id).toBe('n-ok');
    expect(parsed.notes[0]?.content).toBe('hello');
    expect(Number.isFinite(parsed.notes[0]?.updatedAt)).toBe(true);
    expect(parsed.activeId).toBe('n-ok');
  });
});

describe('Clipboard Blur-to-Focus Auto-Clear', () => {
  const origNavigator = globalThis.navigator;
  const origDocument = globalThis.document;
  const origWindow = globalThis.window;

  beforeEach(() => {
    registerNativeClipboardBridge(null);
    vi.useFakeTimers();
  });

  afterEach(() => {
    registerNativeClipboardBridge(null);
    cancelClipboardAutoClear();
    vi.useRealTimers();
    Object.defineProperty(globalThis, 'navigator', { value: origNavigator, configurable: true });
    Object.defineProperty(globalThis, 'document', { value: origDocument, configurable: true });
    Object.defineProperty(globalThis, 'window', { value: origWindow, configurable: true });
  });

  it('defers clipboard scrub while blurred and scrubs once window regains focus', async () => {
    let focused = false;
    let clip = 'top-secret-password';
    const focusListeners = new Set<() => void>();

    const readText = vi.fn(async () => clip);
    const writeText = vi.fn(async (next: string) => {
      clip = next;
    });

    Object.defineProperty(globalThis, 'navigator', {
      value: { clipboard: { readText, writeText } },
      configurable: true,
    });
    Object.defineProperty(globalThis, 'document', {
      value: { hasFocus: () => focused },
      configurable: true,
    });
    Object.defineProperty(globalThis, 'window', {
      value: {
        addEventListener: (type: string, cb: () => void) => {
          if (type === 'focus') focusListeners.add(cb);
        },
        removeEventListener: (type: string, cb: () => void) => {
          if (type === 'focus') focusListeners.delete(cb);
        },
      },
      configurable: true,
    });

    scheduleClipboardAutoClear('top-secret-password', 500);
    await vi.advanceTimersByTimeAsync(500);

    // Still blurred -> must NOT call clipboard API yet
    expect(readText).not.toHaveBeenCalled();
    expect(writeText).not.toHaveBeenCalled();
    expect(clip).toBe('top-secret-password');

    // Focus returns -> deferred scrub runs immediately
    focused = true;
    for (const cb of Array.from(focusListeners)) {
      cb();
    }
    await Promise.resolve();
    await Promise.resolve();
    expect(readText).toHaveBeenCalledTimes(1);
    expect(writeText).toHaveBeenCalledWith('');
    expect(clip).toBe('');
  });

  it('uses registered native clipboard bridge to write and scrub immediately even while blurred without navigator.clipboard.readText', async () => {
    let nativeClip = '';
    const readText = vi.fn(async () => nativeClip);
    const writeText = vi.fn(async (next: string) => {
      nativeClip = next;
    });

    Object.defineProperty(globalThis, 'navigator', {
      value: { clipboard: { readText, writeText } },
      configurable: true,
    });
    Object.defineProperty(globalThis, 'document', {
      value: { hasFocus: () => false },
      configurable: true,
    });

    const writeSensitive = vi.fn(async (text: string) => {
      nativeClip = text;
      return true;
    });
    const clearIfMatches = vi.fn(async (expected: string) => {
      if (nativeClip === expected) {
        nativeClip = '';
        return true;
      }
      return false;
    });
    registerNativeClipboardBridge({ writeSensitive, clearIfMatches });

    const ok = await clipboardAutoClear('vault-secret-999', 500);
    expect(ok).toBe(true);
    expect(writeSensitive).toHaveBeenCalledWith('vault-secret-999');
    expect(writeText).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(500);
    expect(clearIfMatches).toHaveBeenCalledWith('vault-secret-999');
    expect(readText).not.toHaveBeenCalled();
    expect(nativeClip).toBe('');
  });
});

describe('Frontend Core Performance & Transport Lifecycle', () => {
  afterEach(() => {
    resetAetherAPICache();
  });

  it('rejects orphaned pending IPC calls when native transport is re-initialized on the same window', async () => {
    const win: NativeIpcWindow = {};
    const api1 = createNativeRustAPI({ postMessage: () => {} }, win);
    const pendingCall = api1.settings.get();

    // Re-initialize on the same window -> old pending call must reject immediately instead of leaking timer
    const api2 = createNativeRustAPI({ postMessage: () => {} }, win);
    await expect(pendingCall).rejects.toThrow('IPC transport replaced');

    // Circular error payload must not throw during rejection formatting
    const circular: Record<string, unknown> = {};
    circular.self = circular;
    const p2 = api2.settings.get();
    expect(win.__aetherResolve).toBeDefined();
    // Resolve with circular error payload via __aetherResolve
    const sentId = (() => {
      let id = '';
      const api3 = createNativeRustAPI(
        {
          postMessage(raw) {
            id = (JSON.parse(raw) as { id: string }).id;
          },
        },
        win
      );
      void api3.settings.get().catch(() => {});
      return id;
    })();
    await expect(p2).rejects.toThrow('IPC transport replaced');
    expect(() => win.__aetherResolve?.(sentId, false, circular)).not.toThrow();
  });

  it('excludes non-HTTP(S) and mixed-case internal URLs from tab islands', () => {
    const empty = new Set<string>();
    expect(getTabIslandKey({ url: 'AETHER://settings', islandId: null }, true, empty)).toBe('');
    expect(getTabIslandKey({ url: 'data:text/html,hi', islandId: null }, true, empty)).toBe('');
    expect(getTabIslandKey({ url: 'javascript:alert(1)', islandId: null }, true, empty)).toBe('');
    expect(getTabIslandKey({ url: 'https://www.github.com/a', islandId: null }, true, empty)).toBe('github.com');
  });

  it('keeps React 19 state updaters pure in TelemetryProvider and OverlayProviders', () => {
    const telemetrySrc = fs.readFileSync(
      path.join(REPO_ROOT, 'src/renderer/src/store/providers/TelemetryProvider.tsx'),
      'utf8'
    );
    const overlaySrc = fs.readFileSync(
      path.join(REPO_ROOT, 'src/renderer/src/store/providers/OverlayProviders.tsx'),
      'utf8'
    );

    const focusUpdater = telemetrySrc.match(/setFocusTimer\(\(prev\) => \{[\s\S]*?\n      \}\);/);
    expect(focusUpdater?.[0]).toBeTruthy();
    expect(focusUpdater![0]).not.toContain('showToast(');

    expect(overlaySrc).not.toMatch(/setFindBarOpen\(\(wasOpen\) =>/);
    expect(overlaySrc).toContain('findBarOpenRef');
  });

  it('scopes history.deleteDomain by workspaceId across nativeTransport, previewFallback, and HistoryPage', async () => {
    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const win: NativeIpcWindow = {};
    const nativeApi = createNativeRustAPI(
      {
        postMessage(raw: string) {
          const parsed = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          sent.push(parsed);
          queueMicrotask(() => win.__aetherResolve?.(parsed.id, true, 2));
        },
      },
      win
    );

    expect(await nativeApi.history.deleteDomain('example.com', 'ws-work')).toBe(2);
    expect(sent[sent.length - 1]?.args).toEqual(['example.com', 'ws-work']);
    expect(await nativeApi.history.deleteDomain('example.com', null)).toBe(2);
    expect(sent[sent.length - 1]?.args).toEqual(['example.com', null]);

    const previewApi = createPreviewFallbackAPI();
    const wsWork = await previewApi.workspaces.create('Work', 'briefcase', 'cyan');
    const wsIso = await previewApi.workspaces.create('Vaulted', 'lock', 'violet', false, true);

    const tDef = await previewApi.tabs.create({ url: 'https://example.com/a' });
    await previewApi.tabs.navigate(tDef.id, 'https://example.com/b');

    await previewApi.workspaces.switch(wsWork.id);
    const tWork = await previewApi.tabs.create({ url: 'https://example.com/work' });
    await previewApi.tabs.navigate(tWork.id, 'https://example.com/work2');

    await previewApi.workspaces.switch(wsIso.id);
    const tIso = await previewApi.tabs.create({ url: 'https://example.com/secret' });
    await previewApi.tabs.navigate(tIso.id, 'https://example.com/secret2');

    await previewApi.workspaces.switch('ws-default');
    expect(await previewApi.history.deleteDomain('example.com', wsWork.id)).toBe(2);
    expect(await previewApi.history.query('example.com', 50, 'ws-default')).toHaveLength(2);

    // Deleting across 'all' (null) deletes default workspace entries without wiping strictIsolation
    expect(await previewApi.history.deleteDomain('example.com', null)).toBe(2);
    expect(await previewApi.history.query('example.com', 50, 'ws-default')).toHaveLength(0);
    await previewApi.workspaces.switch(wsIso.id);
    expect(await previewApi.history.query('example.com', 50, wsIso.id)).toHaveLength(2);

    const historySrc = fs.readFileSync(
      path.join(REPO_ROOT, 'src/renderer/src/components/pages/HistoryPage.tsx'),
      'utf8'
    );
    expect(historySrc).toMatch(
      /api\.history\.deleteDomain\(\s*host,\s*effectiveScope === 'all' \? null : effectiveScope/
    );
  });
});

describe('UX, Shortcuts, Formatting & i18n Hardening', () => {
  it('handles international keyboard layouts with Ctrl/Meta/Alt in eventToKeyCombo and keeps KEYBOARD_SHORTCUTS parity', () => {
    // Non-ASCII character under Ctrl (e.g. Cyrillic/Turkish layout) falls back to event.code
    expect(
      eventToKeyCombo({
        key: 'Н',
        code: 'KeyY',
        ctrlKey: true,
        metaKey: false,
        altKey: false,
        shiftKey: true,
      } as unknown as KeyboardEvent)
    ).toBe('Ctrl+Shift+Y');

    expect(
      eventToKeyCombo({
        key: 'Dead',
        code: 'Semicolon',
        ctrlKey: true,
        metaKey: false,
        altKey: false,
        shiftKey: false,
      } as unknown as KeyboardEvent)
    ).toBe('Ctrl+;');

    expect(
      eventToKeyCombo({
        key: 'F13',
        code: 'F13',
        ctrlKey: false,
        metaKey: false,
        altKey: false,
        shiftKey: false,
      } as unknown as KeyboardEvent)
    ).toBe('F13');

    // 1:1 parity between KEYBOARD_SHORTCUTS and DEFAULT_SHORTCUT_BINDINGS
    const shortcutMap = new Map(KEYBOARD_SHORTCUTS.map((s) => [s.id, s.accelerator]));
    expect(shortcutMap.size).toBe(Object.keys(DEFAULT_SHORTCUT_BINDINGS).length);
    for (const [id, acc] of Object.entries(DEFAULT_SHORTCUT_BINDINGS)) {
      expect(shortcutMap.get(id)).toBe(acc);
    }
  });

  it('guards format helpers against NaN/Infinity and handles case-insensitive internal URLs', () => {
    expect(formatDate(Number.NaN)).toBe('');
    expect(formatTime(Number.NaN)).toBe('');
    expect(formatDateTime(Number.NaN)).toBe('');
    expect(formatRelativeTime(Number.NaN)).toBe('');
    expect(formatNumber(Number.NaN)).toBe('0');
    expect(isInternalUrl('  AETHER://Settings  ')).toBe(true);
    expect(getHostname('  aether://settings ')).toBe('aether://settings');
  });

  it('performs single-pass i18n interpolation without double-substituting placeholder-like values', async () => {
    await loadLocale('en');
    const out = translateCached('en', 'crash.restoredToast', {
      count: '{count}',
    });
    expect(out).toBe('Restored {count} tabs');
  });
});
