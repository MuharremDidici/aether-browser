import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { pinNavigatorLanguage } from './localeTestUtils';
import {
  DEFAULT_SHORTCUT_BINDINGS,
  eventToKeyCombo,
  findShortcutConflict,
  normalizeKeyCombo,
  resolveEffectiveShortcuts,
} from '../src/shared/shortcuts';
import { IPC_INVOKE } from '../src/shared/ipc';
import {
  createNativeRustAPI,
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import { BrowserProvider } from '../src/renderer/src/store/useBrowserStore';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import tr from '../src/renderer/src/i18n/locales/tr';
import {
  ErrorPage,
  parseErrorPageUrl,
  type ErrorKind,
} from '../src/renderer/src/components/pages/ErrorPage';
import { validateCustomWallpaperUrl } from '../src/renderer/src/components/pages/NewTabPage';
import { toCssBackgroundImageUrl } from '../src/renderer/src/components/pages/newtab/ntpTypes';
import {
  SafeMarkdownPreview,
  isSafeHttpUrl,
  parseNotesPayload,
  serializeNotesPayload,
} from '../src/renderer/src/components/panels/QuickNotesPanel';

interface MockNativeWindow {
  ipc?: { postMessage: (msg: string) => void };
  __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
}

describe('Shared Keyboard Shortcuts (src/shared/shortcuts.ts)', () => {
  it('normalizes key combos into canonical Ctrl+Alt+Shift+Key order', () => {
    expect(normalizeKeyCombo('ctrl+shift+t')).toBe('Ctrl+Shift+T');
    expect(normalizeKeyCombo('shift + alt + ctrl + arrowleft')).toBe('Ctrl+Alt+Shift+Left');
    expect(normalizeKeyCombo('commandorcontrol+k')).toBe('Ctrl+K');
    expect(normalizeKeyCombo('meta+comma')).toBe('Ctrl+Comma');
    expect(normalizeKeyCombo('cmd+spacebar')).toBe('Ctrl+Space');
    expect(normalizeKeyCombo('esc')).toBe('Escape');
    expect(normalizeKeyCombo('f11')).toBe('F11');
    expect(normalizeKeyCombo('ctrl++')).toBe('Ctrl++');
    expect(normalizeKeyCombo('ctrl+plus')).toBe('Ctrl++');
    expect(normalizeKeyCombo('+')).toBe('+');

    // Modifier-only or empty inputs yield ''
    expect(normalizeKeyCombo('')).toBe('');
    expect(normalizeKeyCombo('   ')).toBe('');
    expect(normalizeKeyCombo('Control')).toBe('');
    expect(normalizeKeyCombo('Ctrl+Shift')).toBe('');
  });

  it('converts DOM KeyboardEvent descriptors with eventToKeyCombo', () => {
    expect(
      eventToKeyCombo({ key: 'k', ctrlKey: true, metaKey: false, altKey: false, shiftKey: false })
    ).toBe('Ctrl+K');
    expect(
      eventToKeyCombo({
        key: 'ArrowRight',
        ctrlKey: false,
        metaKey: false,
        altKey: true,
        shiftKey: false,
      })
    ).toBe('Alt+Right');
    expect(
      eventToKeyCombo({
        key: 'Shift',
        ctrlKey: true,
        metaKey: false,
        altKey: false,
        shiftKey: true,
      })
    ).toBeNull();
  });

  it('resolves effective shortcuts with normalized overrides while ignoring invalid or unknown entries', () => {
    const defaults = resolveEffectiveShortcuts();
    expect(Object.keys(defaults)).toHaveLength(Object.keys(DEFAULT_SHORTCUT_BINDINGS).length);
    expect(defaults['tab.new']).toBe('Ctrl+T');
    expect(defaults['view.verticalTabs']).toBe('Alt+Shift+V');
    expect(defaults['tools.bookmarks']).toBe('Ctrl+Shift+O');
    expect(defaults['tab.mute']).toBe('Ctrl+M');
    expect(defaults['nav.focusSearch']).toBe('Ctrl+E');
    expect(defaults['tools.findNext']).toBe('Ctrl+G');
    expect(defaults['tools.findPrev']).toBe('Ctrl+Shift+G');

    const resolved = resolveEffectiveShortcuts({
      'tab.new': 'shift+ctrl+n',
      'nav.reload': 'ctrl',
      'unknown.action': 'Ctrl+Q',
    });

    expect(resolved['tab.new']).toBe('Ctrl+Shift+N');
    expect(resolved['nav.reload']).toBe(DEFAULT_SHORTCUT_BINDINGS['nav.reload']);
    expect('unknown.action' in resolved).toBe(false);
  });

  it('detects shortcut conflicts across actions and ignores self-matches', () => {
    const bindings = resolveEffectiveShortcuts();
    expect(findShortcutConflict('ctrl+w', 'tab.new', bindings)).toBe('tab.close');
    expect(findShortcutConflict('Ctrl+W', 'tab.close', bindings)).toBeNull();
    expect(findShortcutConflict('Ctrl+Alt+Shift+F9', 'tab.new', bindings)).toBeNull();
    expect(findShortcutConflict('Control', 'tab.new', bindings)).toBeNull();
  });
});

describe('ErrorPage SSR rendering across error kinds', () => {
  let restoreNavigator: (() => void) | null = null;

  beforeEach(async () => {
    restoreNavigator = pinNavigatorLanguage('tr-TR');
    await loadLocale('tr');
  });

  afterEach(() => {
    restoreNavigator?.();
    restoreNavigator = null;
    resetLocaleCache();
    resetAetherAPICache();
  });

  it('parses error URL params safely and falls back to generic on unknown kinds', () => {
    expect(
      parseErrorPageUrl(
        'aether://error?url=https%3A%2F%2Fexample.com&kind=dns&code=ERR_NAME_NOT_RESOLVED'
      )
    ).toEqual({
      targetUrl: 'https://example.com',
      kind: 'dns',
      code: 'ERR_NAME_NOT_RESOLVED',
    });

    expect(parseErrorPageUrl('aether://error?kind=unknown-kind')).toEqual({
      targetUrl: '',
      kind: 'generic',
      code: '',
    });
  });

  it('renders offline, dns, cert, blocked, and generic variants cleanly via SSR', () => {
    const cases: Array<{ kind: ErrorKind; titleKey: string; descKey: string; code: string }> = [
      {
        kind: 'offline',
        titleKey: 'error.offlineTitle',
        descKey: 'error.offlineDesc',
        code: 'ERR_INTERNET_DISCONNECTED',
      },
      {
        kind: 'dns',
        titleKey: 'error.dnsTitle',
        descKey: 'error.dnsDesc',
        code: 'ERR_NAME_NOT_RESOLVED',
      },
      {
        kind: 'cert',
        titleKey: 'error.certTitle',
        descKey: 'error.certDesc',
        code: 'ERR_CERT_AUTHORITY_INVALID',
      },
      {
        kind: 'blocked',
        titleKey: 'error.blockedTitle',
        descKey: 'error.blockedDesc',
        code: 'SAFE_BROWSING',
      },
      {
        kind: 'generic',
        titleKey: 'error.genericTitle',
        descKey: 'error.genericDesc',
        code: 'ERR_FAILED',
      },
    ];

    for (const tc of cases) {
      const errorUrl = `aether://error?url=${encodeURIComponent('https://broken.example/path')}&kind=${tc.kind}&code=${tc.code}`;
      const html = renderToStaticMarkup(
        React.createElement(
          BrowserProvider,
          null,
          React.createElement(
            I18nProvider,
            null,
            React.createElement(ErrorPage, { url: errorUrl })
          )
        )
      );

      const decodedHtml = html.replace(/&#x27;/g, "'");
      expect(decodedHtml).toContain(`data-error-kind="${tc.kind}"`);
      expect(decodedHtml).toContain(tr[tc.titleKey]);
      expect(decodedHtml).toContain(tr[tc.descKey]);
      expect(decodedHtml).toContain('https://broken.example/path');
      expect(decodedHtml).toContain(tr['error.retry']);
      expect(decodedHtml).toContain(tr['error.goBack']);
      expect(decodedHtml).toContain(tr['error.goHome']);
      expect(decodedHtml).toContain(tr['error.technicalDetails']);
    }
  });
});

describe('NewTabPage custom wallpaper URL validation', () => {
  it('accepts safe https:// and raster base64 data:image URIs while rejecting unsafe protocols and injections', () => {
    expect(validateCustomWallpaperUrl('  https://images.example.com/wall.jpg?w=1920  ')).toBe(
      'https://images.example.com/wall.jpg?w=1920'
    );

    const pngDataUri = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB';
    const webpCharsetUri = 'data:image/webp;charset=utf-8;base64,UklGRh4AAABXRUJQ';
    expect(validateCustomWallpaperUrl(pngDataUri)).toBe(pngDataUri);
    expect(validateCustomWallpaperUrl(webpCharsetUri)).toBe(webpCharsetUri);

    // Unsafe schemes & XSS payloads must be rejected
    expect(validateCustomWallpaperUrl('')).toBeNull();
    expect(validateCustomWallpaperUrl(null)).toBeNull();
    expect(validateCustomWallpaperUrl('http://insecure.example/bg.png')).toBeNull();
    expect(validateCustomWallpaperUrl('javascript:alert(1)')).toBeNull();
    expect(validateCustomWallpaperUrl('file:///C:/Windows/wallpaper.jpg')).toBeNull();
    expect(validateCustomWallpaperUrl('data:image/svg+xml;base64,PHN2Zy8+')).toBeNull();
    expect(validateCustomWallpaperUrl('data:text/html;base64,PHNjcmlwdD4=')).toBeNull();
    expect(validateCustomWallpaperUrl('https://evil.test/a.png" onload="alert(1)')).toBeNull();
    expect(validateCustomWallpaperUrl('https://evil.test/a.png\nbackground:red')).toBeNull();

    // Escapes quotes/backslashes when formatting CSS background-image
    expect(toCssBackgroundImageUrl('https://images.example.com/wall.png')).toBe(
      'url("https://images.example.com/wall.png")'
    );
  });
});

describe('QuickNotesPanel safe markdown rendering', () => {
  it('renders structured markdown safely and neutralizes raw HTML, script tags, and unsafe link schemes', () => {
    const markdown = [
      '# Meeting Notes',
      '',
      'Some **bold** and *italic* text with `inlineCode()`.',
      '',
      '- [Safe Link](https://aether.dev/docs)',
      '- [XSS Link](javascript:alert(1))',
      '- [Data Link](data:text/html,<script>alert(1)</script>)',
      '',
      '> Quoted line with <script>alert("xss")</script> and <img src=x onerror=alert(1)>',
      '',
      '```ts',
      'const x = "<script>boom()</script>";',
      '```',
    ].join('\n');

    const html = renderToStaticMarkup(
      React.createElement(SafeMarkdownPreview, { content: markdown })
    );

    // Structured elements rendered
    expect(html).toContain('<h1');
    expect(html).toContain('Meeting Notes</h1>');
    expect(html).toContain('<strong');
    expect(html).toContain('<em');
    expect(html).toContain('<code');
    expect(html).toContain('href="https://aether.dev/docs"');
    expect(html).toContain('rel="noopener noreferrer"');
    expect(html).toContain('<blockquote');
    expect(html).toContain('<pre');

    // No executable HTML or dangerous URI schemes rendered
    expect(html).not.toContain('<script>');
    expect(html).not.toContain('<img');
    expect(html).not.toContain('href="javascript:');
    expect(html).not.toContain('href="data:');
    // Escaped literally as text
    expect(html).toContain('&lt;script&gt;alert(&quot;xss&quot;)&lt;/script&gt;');
    expect(html).toContain('&lt;img src=x onerror=alert(1)&gt;');

    expect(isSafeHttpUrl('https://aether.dev')).toBe(true);
    expect(isSafeHttpUrl('http://localhost:5173')).toBe(true);
    expect(isSafeHttpUrl('javascript:alert(1)')).toBe(false);
    expect(isSafeHttpUrl('data:text/html,hi')).toBe(false);
  });

  it('migrates legacy plain-text notes and round-trips v2 multi-note payloads', () => {
    const legacy = parseNotesPayload('Legacy plain text note');
    expect(legacy.notes).toHaveLength(1);
    expect(legacy.notes[0]!.content).toBe('Legacy plain text note');

    const serialized = serializeNotesPayload(
      [
        { id: 'n1', title: 'First', content: 'Hello', updatedAt: 1 },
        { id: 'n2', title: 'Second', content: 'World', updatedAt: 2 },
      ],
      'n2'
    );
    const roundTripped = parseNotesPayload(serialized);
    expect(roundTripped.activeId).toBe('n2');
    expect(roundTripped.notes.map((n) => n.title)).toEqual(['First', 'Second']);
  });
});

describe('Wave 2 aetherClient & previewFallback API methods', () => {
  afterEach(() => {
    resetAetherAPICache();
  });

  it('wires vault.checkBreaches, vault.setAutoLock, screenshot.capture(region, clip), and importer.run options over native RPC', async () => {
    const calls: Array<{ channel: string; args: unknown[] }> = [];
    const win: MockNativeWindow = {};
    const api = createNativeRustAPI(
      {
        postMessage(raw: string) {
          const parsed = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          calls.push({ channel: parsed.channel, args: parsed.args });
          queueMicrotask(() => {
            if (parsed.channel === IPC_INVOKE.VAULT_SET_AUTO_LOCK) {
              win.__aetherResolve?.(parsed.id, true, {
                initialized: true,
                unlocked: true,
                entryCount: 2,
                usesSafeStorage: true,
                autoLockMinutes: 30,
              });
            } else if (parsed.channel === IPC_INVOKE.VAULT_CHECK_BREACHES) {
              win.__aetherResolve?.(parsed.id, true, {
                checkedCount: 2,
                breachedEntries: [{ id: 'v1', title: 'Legacy', count: 42 }],
                checkedAt: 1700000000000,
              });
            } else if (parsed.channel === IPC_INVOKE.SCREENSHOT_CAPTURE) {
              win.__aetherResolve?.(parsed.id, true, {
                ok: true,
                mode: 'region',
                dataUrl: 'data:image/png;base64,AA==',
                width: 320,
                height: 180,
                savedPath: 'C:\\shot.png',
              });
            } else if (parsed.channel === IPC_INVOKE.IMPORTER_RUN) {
              win.__aetherResolve?.(parsed.id, true, {
                browserId: 'chrome',
                bookmarksImported: 4,
                skippedDuplicates: 1,
                historyImported: 12,
                passwordsImported: 3,
              });
            } else {
              win.__aetherResolve?.(parsed.id, true, null);
            }
          });
        },
      },
      win
    );

    const status = await api.vault.setAutoLock(30);
    expect(status.autoLockMinutes).toBe(30);
    expect(calls.find((c) => c.channel === IPC_INVOKE.VAULT_SET_AUTO_LOCK)?.args).toEqual([30]);

    const breaches = await api.vault.checkBreaches();
    expect(breaches.checkedCount).toBe(2);
    expect(breaches.breachedEntries).toEqual([{ id: 'v1', title: 'Legacy', count: 42 }]);

    const clip = { x: 10, y: 20, width: 320, height: 180 };
    const shot = await api.screenshot.capture('region', clip);
    expect(shot).toMatchObject({ ok: true, mode: 'region', width: 320, height: 180 });
    expect(calls.find((c) => c.channel === IPC_INVOKE.SCREENSHOT_CAPTURE)?.args).toEqual([
      'region',
      clip,
    ]);

    const imp = await api.importer.run('chrome', {
      bookmarks: true,
      history: true,
      passwordsCsv: 'name,url,username,password\nSite,https://site.test,alice,secret123',
    });
    expect(imp).toMatchObject({
      browserId: 'chrome',
      bookmarksImported: 4,
      historyImported: 12,
      passwordsImported: 3,
    });
    expect(calls.find((c) => c.channel === IPC_INVOKE.IMPORTER_RUN)?.args[0]).toEqual({
      browserId: 'chrome',
      bookmarks: true,
      history: true,
      passwordsCsv: 'name,url,username,password\nSite,https://site.test,alice,secret123',
    });
  });

  it('implements vault.setAutoLock, vault.checkBreaches, screenshot.capture(region, clip), and importer.run CSV in previewFallback', async () => {
    const api = createPreviewFallbackAPI();

    // Auto-lock updates vault status + settings
    const status = await api.vault.setAutoLock(45);
    expect(status.autoLockMinutes).toBe(45);
    expect((await api.settings.get()).vaultAutoLockMinutes).toBe(45);

    // Breach check reports locked error before unlock
    const lockedBreach = await api.vault.checkBreaches();
    expect(lockedBreach.error).toBeTruthy();
    expect(lockedBreach.checkedCount).toBe(0);

    // Setup vault, save weak/breached + strong entries, verify breach detection
    await api.vault.setup('MasterPass!23');
    await api.vault.save({
      title: 'Exposed Site',
      origin: 'https://exposed.example',
      username: 'alice',
      password: 'password123',
    });
    await api.vault.save({
      title: 'Strong Site',
      origin: 'https://strong.example',
      username: 'alice',
      password: 'V3ry$tr0ng!Unique#Pass99',
    });
    const report = await api.vault.checkBreaches();
    expect(report.checkedCount).toBe(2);
    expect(report.breachedEntries).toHaveLength(1);
    expect(report.breachedEntries[0]!.title).toBe('Exposed Site');
    expect(report.breachedEntries[0]!.count).toBeGreaterThan(0);

    // Region screenshot clip dimensions
    const regionShot = await api.screenshot.capture('region', {
      x: 50,
      y: 60,
      width: 420,
      height: 260,
    });
    expect(regionShot).not.toBeNull();
    expect(regionShot?.ok).toBe(true);
    expect(regionShot?.mode).toBe('region');
    expect(regionShot?.width).toBe(420);
    expect(regionShot?.height).toBe(260);

    // CSV password import into unlocked vault
    const imp = await api.importer.run('chrome', {
      bookmarks: false,
      history: false,
      passwordsCsv: [
        'name,url,username,password',
        'Example,https://example.org,bob,ImportedPass!99',
      ].join('\n'),
    });
    expect(imp.browserId).toBe('chrome');
    expect(imp.passwordsImported).toBe(1);
    const list = await api.vault.list();
    expect(list.some((e) => e.origin === 'https://example.org')).toBe(true);
  });

  it('falls back to event.code in eventToKeyCombo for Alt+Shift+E / Dead keys', () => {
    expect(
      eventToKeyCombo({
        key: 'Dead',
        code: 'KeyE',
        ctrlKey: false,
        metaKey: false,
        altKey: true,
        shiftKey: true,
      } as unknown as KeyboardEvent)
    ).toBe('Alt+Shift+E');

    expect(
      eventToKeyCombo({
        key: '€',
        code: 'KeyE',
        ctrlKey: true,
        metaKey: false,
        altKey: true,
        shiftKey: false,
      } as unknown as KeyboardEvent)
    ).toBe('Ctrl+Alt+E');
  });

  it('auto-creates a New Tab when switching to an empty previewFallback workspace and computes real vault health', async () => {
    const api = createPreviewFallbackAPI();

    // Workspace switch into newly created empty workspace should auto-create aether://newtab
    const createdWs = await api.workspaces.create('QA Workspace', 'briefcase', 'cyan');
    expect(createdWs.id).toBeTruthy();
    await api.workspaces.switch(createdWs.id);
    const snap = await api.app.getSnapshot();
    expect(snap.activeWorkspaceId).toBe(createdWs.id);
    const tabsInNewWs = snap.tabs.filter((t) => t.workspaceId === createdWs.id);
    expect(tabsInNewWs.length).toBeGreaterThanOrEqual(1);
    expect(tabsInNewWs[0]!.url).toBe('aether://newtab');
    expect(snap.activeTabId).toBe(tabsInNewWs[0]!.id);

    // Vault health should score weak/short passwords below 100
    await api.vault.setup('MasterPass!23');
    await api.vault.save({
      title: 'Weak Entry',
      origin: 'https://weak.example',
      username: 'alice',
      password: 'password123',
    });
    const health = await api.vault.getHealth();
    expect(health.totalEntries).toBe(1);
    expect(health.weakCount).toBeGreaterThanOrEqual(1);
    expect(health.score).toBeLessThan(100);
  });
});
