import { afterEach, describe, expect, it } from 'vitest';
import {
  DEFAULT_BOOST_CONFIG,
  compileBoostCss,
  createNativeRustAPI,
  createPreviewFallbackAPI,
  isBoostActive,
  normalizeBoostConfig,
  normalizeContextActionResult,
  normalizeOkResult,
  normalizePdfResult,
  rangeToMs,
  resetAetherAPICache,
  stripTrackingParamsLocal,
} from '../src/renderer/src/services/aetherClient';
import { IPC_EVENTS, IPC_INVOKE } from '../src/shared/ipc';

interface MockNativeWindow {
  ipc?: { postMessage: (msg: string) => void };
  __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
  __aetherEmit?: (channel: string, payload: unknown) => void;
}

describe('aetherClient pure helpers', () => {
  it('compiles boost CSS for forceDark, fontScale (percent & multiplier), tint, and custom CSS', () => {
    const cssPercent = compileBoostCss({
      ...DEFAULT_BOOST_CONFIG,
      forceDark: true,
      fontScale: 120,
      sepiaTint: true,
      customCss: 'body { line-height: 1.8; }',
    });
    expect(cssPercent).toContain('invert(0.92) hue-rotate(180deg)');
    expect(cssPercent).toContain('sepia(0.28)');
    expect(cssPercent).toContain('font-size: 120% !important');
    expect(cssPercent).toContain('body { line-height: 1.8; }');

    const cssMultiplier = compileBoostCss({
      ...DEFAULT_BOOST_CONFIG,
      fontScale: 1.25,
    });
    expect(cssMultiplier).toContain('font-size: 125% !important');

    expect(compileBoostCss({ ...DEFAULT_BOOST_CONFIG, enabled: false, forceDark: true })).toBe('');
  });

  it('normalizes boost configs without duplicate css key and preserves flags', () => {
    expect(isBoostActive(DEFAULT_BOOST_CONFIG)).toBe(false);
    expect(isBoostActive({ ...DEFAULT_BOOST_CONFIG, forceDark: true })).toBe(true);
    const normalized = normalizeBoostConfig('https://example.com', {
      forceDark: true,
      sepiaTint: true,
      grayscale: true,
      hideImages: true,
      customCss: 'body { line-height: 1.8; }',
    });
    expect(normalized.host).toBe('https://example.com');
    expect(normalized.readerTint).toBe('sepia');
    expect(normalized.sepiaTint).toBe(true);
    expect(normalized.grayscale).toBe(true);
    expect(normalized.hideImages).toBe(true);
    expect(normalized.customCss).toBe('body { line-height: 1.8; }');
    expect('css' in normalized).toBe(false);

    // Migrates legacy `css` property into canonical `customCss` without emitting `css`
    const migrated = normalizeBoostConfig('https://legacy.example', {
      css: 'main { max-width: 70ch; }',
    });
    expect(migrated.customCss).toBe('main { max-width: 70ch; }');
    expect('css' in migrated).toBe(false);
  });

  it('normalizes Rust IPC return shapes for ok, pdf, context-action, and time ranges', () => {
    expect(normalizeOkResult(true)).toEqual({ ok: true });
    expect(normalizeOkResult(false)).toEqual({ ok: false });
    expect(normalizeOkResult({ ok: true })).toEqual({ ok: true });

    expect(normalizePdfResult('C:\\Users\\test\\doc.pdf')).toEqual({
      ok: true,
      path: 'C:\\Users\\test\\doc.pdf',
    });
    expect(normalizePdfResult({ ok: true, path: '/tmp/out.pdf' })).toEqual({
      ok: true,
      path: '/tmp/out.pdf',
    });
    expect(normalizePdfResult(null)).toEqual({ ok: false, path: null });

    expect(normalizeContextActionResult(true)).toEqual({ ok: true });
    expect(normalizeContextActionResult({ ok: true, path: 'C:\\img.png' })).toEqual({
      ok: true,
      path: 'C:\\img.png',
    });

    expect(rangeToMs('hour')).toBe(3_600_000);
    expect(rangeToMs('day')).toBe(86_400_000);
    expect(rangeToMs('week')).toBe(7 * 86_400_000);
    expect(rangeToMs('all')).toBeNull();
  });

  it('strips tracking query parameters while preserving benign params', () => {
    const cleaned = stripTrackingParamsLocal(
      'https://example.com/article?id=42&utm_source=twitter&fbclid=abc123&gclid=xyz&page=2'
    );
    const u = new URL(cleaned);
    expect(u.searchParams.get('id')).toBe('42');
    expect(u.searchParams.get('page')).toBe('2');
    expect(u.searchParams.get('utm_source')).toBeNull();
    expect(u.searchParams.get('fbclid')).toBeNull();
    expect(u.searchParams.get('gclid')).toBeNull();
  });
});

describe('createNativeRustAPI JSON-RPC transport', () => {
  afterEach(() => {
    resetAetherAPICache();
  });

  it('sends framed JSON-RPC requests and resolves normalized Rust responses', async () => {
    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const win: MockNativeWindow = {};
    const ipc = {
      postMessage(msg: string) {
        const parsed = JSON.parse(msg) as { id: string; channel: string; args: unknown[] };
        sent.push(parsed);
        queueMicrotask(() => {
          if (parsed.channel === IPC_INVOKE.TAB_PIP) {
            win.__aetherResolve?.(parsed.id, true, true);
          } else if (parsed.channel === IPC_INVOKE.TAB_TRANSLATE_RESTORE) {
            win.__aetherResolve?.(parsed.id, true, true);
          } else if (parsed.channel === IPC_INVOKE.TAB_SAVE_PDF) {
            win.__aetherResolve?.(parsed.id, true, { ok: true, path: 'C:\\page.pdf' });
          } else if (parsed.channel === IPC_INVOKE.BOOSTS_SAVE) {
            win.__aetherResolve?.(parsed.id, true, null);
          } else if (parsed.channel === IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA) {
            win.__aetherResolve?.(parsed.id, true, true);
          } else if (parsed.channel === IPC_INVOKE.VAULT_UNLOCK) {
            win.__aetherResolve?.(parsed.id, false, 'Invalid master password');
          } else {
            win.__aetherResolve?.(parsed.id, true, null);
          }
        });
      },
    };

    const api = createNativeRustAPI(ipc, win);

    expect(await api.tabs.togglePip('tab-1')).toEqual({ ok: true });
    expect(await api.tabs.translateRestore('tab-1')).toEqual({ ok: true });
    expect(await api.tabs.printToPdf('tab-1')).toEqual({ ok: true, path: 'C:\\page.pdf' });

    await api.boosts.save('https://example.com', {
      ...DEFAULT_BOOST_CONFIG,
      forceDark: true,
      sepiaTint: true,
      grayscale: false,
      hideImages: true,
      customCss: 'body { opacity: 0.98; }',
    });
    const boostCall = sent.find((m) => m.channel === IPC_INVOKE.BOOSTS_SAVE);
    expect(boostCall).toBeDefined();
    const boostArg = boostCall!.args[0] as {
      origin: string;
      config: {
        css?: string;
        customCss: string;
        forceDark: boolean;
        sepiaTint: boolean;
        grayscale: boolean;
        hideImages: boolean;
      };
    };
    expect(boostArg.origin).toBe('https://example.com');
    expect(boostArg.config.forceDark).toBe(true);
    expect(boostArg.config.sepiaTint).toBe(true);
    expect(boostArg.config.grayscale).toBe(false);
    expect(boostArg.config.hideImages).toBe(true);
    expect(boostArg.config.customCss).toBe('body { opacity: 0.98; }');
    expect('css' in boostArg.config).toBe(false);

    await api.security.clearBrowsingData({ history: true, storage: true, range: 'day' });
    const clearCall = sent.find((m) => m.channel === IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA);
    expect(clearCall?.args[0]).toMatchObject({
      history: true,
      localStorage: true,
      rangeMs: 86_400_000,
    });

    await expect(api.vault.unlock('wrong')).rejects.toThrow('Invalid master password');
  });

  it('surfaces native IPC errors on boosts.save/delete/apply instead of swallowing', async () => {
    const win: MockNativeWindow = {};
    const api = createNativeRustAPI(
      {
        postMessage(msg: string) {
          const parsed = JSON.parse(msg) as { id: string };
          queueMicrotask(() => win.__aetherResolve?.(parsed.id, false, 'Boost save failed'));
        },
      },
      win
    );

    await expect(
      api.boosts.save('https://example.com', { ...DEFAULT_BOOST_CONFIG, forceDark: true })
    ).rejects.toThrow('Boost save failed');
    await expect(api.boosts.delete('https://example.com')).rejects.toThrow('Boost save failed');
    await expect(api.boosts.apply('tab-1', 'html {}')).rejects.toThrow('Boost save failed');
  });

  it('delivers push events via __aetherEmit and supports unsubscribing', () => {
    const win: MockNativeWindow = {};
    const api = createNativeRustAPI({ postMessage: () => {} }, win);
    const received: string[] = [];
    const unsub = api.on.statusBarText((p) => received.push(p.text));

    win.__aetherEmit?.(IPC_EVENTS.STATUS_BAR_TEXT, { text: 'https://aether.dev' });
    unsub();
    win.__aetherEmit?.(IPC_EVENTS.STATUS_BAR_TEXT, { text: 'ignored' });

    expect(received).toEqual(['https://aether.dev']);
  });
});

describe('createPreviewFallbackAPI in-memory behavior', () => {
  it('supports tabs, workspaces, resource limiter, per-site shield overrides, vault & panicBurn', async () => {
    const api = createPreviewFallbackAPI();

    const snap = await api.app.getSnapshot();
    expect(snap.tabs).toHaveLength(1);
    expect(snap.workspaces).toHaveLength(4);

    // Tabs + close + reopen
    const t2 = await api.tabs.create({ url: 'https://example.com' });
    expect(t2.url).toBe('https://example.com');
    await api.tabs.close(t2.id);
    const reopened = await api.tabs.reopenClosed();
    expect(reopened?.url).toBe('https://example.com');

    // Workspace rename
    const updatedWs = await api.workspaces.update('ws-work', { name: 'Engineering' });
    expect(updatedWs?.name).toBe('Engineering');

    // Resource Limiter
    const lim = await api.performance.updateLimiter({
      cpuLimitEnabled: true,
      cpuLimitPercent: 50,
      ramLimitEnabled: true,
      ramLimitMb: 2048,
    });
    expect(lim.cpuLimitEnabled).toBe(true);
    expect(lim.ramLimitMb).toBe(2048);

    // Per-site Shield Override
    const cfg = await api.security.setSiteOverride('news.ycombinator.com', {
      blockScripts: true,
    });
    expect(cfg.siteOverrides['news.ycombinator.com']?.blockScripts).toBe(true);
    const clearedCfg = await api.security.setSiteOverride('news.ycombinator.com', null);
    expect(clearedCfg.siteOverrides['news.ycombinator.com']).toBeUndefined();

    // Vault save + TOTP + Health
    await api.vault.setup('MasterPass!23');
    const saved = await api.vault.save({
      title: 'GitHub',
      origin: 'https://github.com',
      username: 'alice',
      password: 'SuperSecret!Password99',
      totpSecret: 'JBSWY3DPEHPK3PXP',
    });
    expect(saved.hasTotp).toBe(true);
    const totp = await api.vault.getTotp(saved.id);
    expect(totp?.code).toHaveLength(6);
    expect(totp?.remainingSecs).toBeGreaterThan(0);
    const health = await api.vault.getHealth();
    expect(health.totalEntries).toBe(1);
    expect(health.missingTotpCount).toBe(0);

    // Panic Burn
    await api.tabs.create({ url: 'https://secret.example', isPrivate: true });
    const burned = await api.security.panicBurn();
    expect(burned.ok).toBe(true);
    const afterBurn = await api.app.getSnapshot();
    expect(afterBurn.tabs.some((t) => t.isPrivate)).toBe(false);
  });

  it('closes only non-pinned tabs to the right in the same workspace via closeToRight', async () => {
    const api = createPreviewFallbackAPI();
    const anchor = await api.tabs.create({ url: 'https://anchor.example' });
    const otherWs = await api.tabs.create({
      url: 'https://work.example',
      workspaceId: 'ws-work',
      activate: false,
    });
    const right1 = await api.tabs.create({ url: 'https://right1.example' });
    const rightPinned = await api.tabs.create({
      url: 'https://pinned.example',
      isPinned: true,
      activate: false,
    });
    const right2 = await api.tabs.create({ url: 'https://right2.example', activate: true });

    const closedCount = await api.tabs.closeToRight(anchor.id);
    expect(closedCount).toBe(2);

    const snap = await api.app.getSnapshot();
    const remainingIds = snap.tabs.map((t) => t.id);
    expect(remainingIds).toContain(anchor.id);
    expect(remainingIds).toContain(otherWs.id);
    expect(remainingIds).toContain(rightPinned.id);
    expect(remainingIds).not.toContain(right1.id);
    expect(remainingIds).not.toContain(right2.id);
    expect(snap.activeTabId).toBe(anchor.id);

    const closed = await api.tabs.getClosed();
    expect(closed.map((c) => c.url)).toContain('https://right1.example');
    expect(closed.map((c) => c.url)).toContain('https://right2.example');

    const updIdle = await api.updater.getState();
    expect(updIdle.status).toBe('idle');
    const updChecked = await api.updater.check();
    expect(updChecked.status).toBe('up-to-date');
    expect(updChecked.latestVersion).toBe(updChecked.currentVersion);
  });
});
