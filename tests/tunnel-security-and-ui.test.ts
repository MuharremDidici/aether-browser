import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { readProdSourceOrDir } from './sourceReadUtils';
import { pinNavigatorLanguage } from './localeTestUtils';
import {
  BrowserProvider,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  OverlayContext,
  SettingsCoreContext,
  TunnelContext,
  useOverlayCore,
  useSettingsCore,
  useTunnel,
  type OverlayContextValue,
  type OverlayCoreContextValue,
  type TunnelContextValue,
} from '../src/renderer/src/store/useBrowserStore';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import {
  createNativeRustAPI,
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import { IPC_EVENTS, IPC_INVOKE } from '../src/shared/ipc';
import type { TunnelConfig, TunnelStatus, TunnelTestResult } from '../src/shared/security-types';
import { TunnelPopover } from '../src/renderer/src/components/popovers/TunnelPopover';
import { Toolbar } from '../src/renderer/src/components/Toolbar';
import { PrivacySecuritySection } from '../src/renderer/src/components/settings/PrivacySecuritySection';

const REPO_ROOT = path.resolve(__dirname, '..');
const TUNNEL_SRC_DIR = path.join(REPO_ROOT, 'crates/aether-tunnel/src');

function listFilesRecursive(dir: string, ext: string): string[] {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  const files: string[] = [];
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...listFilesRecursive(full, ext));
    } else if (entry.isFile() && entry.name.endsWith(ext)) {
      files.push(full);
    }
  }
  return files;
}

function stripTestModuleAndComments(rustSource: string): string {
  const match = rustSource.match(/#\[cfg\(test\)\]\s*mod\s+[a-zA-Z0-9_]+\s*\{/);
  const prod =
    match && match.index !== undefined ? rustSource.slice(0, match.index) : rustSource;
  return prod.replace(/^\s*\/\/.*$/gm, '');
}

interface MockNativeWindow {
  ipc?: { postMessage: (msg: string) => void };
  __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
  __aetherEmit?: (channel: string, payload: unknown) => void;
}

describe('Aether Tunnel Defaults & Preview Fallback API', () => {
  beforeEach(() => {
    resetLocaleCache();
  });

  afterEach(() => {
    resetAetherAPICache();
    resetLocaleCache();
  });

  it('defines secure default TunnelConfig and TunnelStatus matching Rust models', () => {
    expect(DEFAULT_TUNNEL_CONFIG).toEqual({
      mode: 'off',
      autoConnectOnStart: false,
      dpiSplitSni: true,
      dpiChunkSize: 2,
      blockLanInTor: true,
      torEphemeralPrivate: true,
      torExitCountry: '',
      customProxyUrl: '',
      torBridges: [],
    });

    expect(DEFAULT_TUNNEL_STATUS).toEqual({
      mode: 'off',
      state: 'off',
      proxyPort: 0,
      torBootstrapPercent: 0,
      torStatusText: '',
      activeConnections: 0,
      bytesProxied: 0,
      dohProvider: 'cloudflare',
      lastError: null,
      torExitCountry: '',
      customProxyDisplay: '',
    });
  });

  it('implements mode switching, config clamping, circuit rotation, and tests in preview fallback API', async () => {
    const api = createPreviewFallbackAPI();
    const events: TunnelStatus[] = [];
    const unsub = api.on.tunnelStatusChanged((s) => events.push(s));

    const snapshot = await api.app.getSnapshot();
    expect(snapshot.settings.tunnel).toEqual(DEFAULT_TUNNEL_CONFIG);

    const initial = await api.tunnel.getStatus();
    expect(initial.mode).toBe('off');
    expect(initial.state).toBe('off');
    expect(initial.proxyPort).toBe(0);

    // Switch to Secure DNS (DoH-only)
    const dohMode = await api.tunnel.setMode('doh');
    expect(dohMode.mode).toBe('doh');
    expect(dohMode.state).toBe('connected');
    expect(dohMode.proxyPort).toBeGreaterThan(0);

    const dohTest = await api.tunnel.testConnection();
    expect(dohTest.ok).toBe(true);
    expect(dohTest.mode).toBe('doh');
    expect(dohTest.dohOk).toBe(true);

    // Switch to Fast DPI
    const fastDpi = await api.tunnel.setMode('fast-dpi');
    expect(fastDpi.mode).toBe('fast-dpi');
    expect(fastDpi.state).toBe('connected');
    expect(fastDpi.proxyPort).toBeGreaterThan(0);

    const fastTest = await api.tunnel.testConnection();
    expect(fastTest.ok).toBe(true);
    expect(fastTest.mode).toBe('fast-dpi');
    expect(fastTest.dohOk).toBe(true);
    expect(typeof fastTest.latencyMs).toBe('number');

    // Switch to Tor
    const tor = await api.tunnel.setMode('tor');
    expect(tor.mode).toBe('tor');
    expect(tor.state).toBe('connected');
    expect(tor.torBootstrapPercent).toBe(100);

    const rotated = await api.tunnel.newTorCircuit();
    expect(rotated).toEqual({ ok: true });

    // Update config clamps dpiChunkSize to [1, 32]
    const updated = await api.tunnel.updateConfig({
      dpiChunkSize: 999,
      dpiSplitSni: false,
      blockLanInTor: false,
      autoConnectOnStart: true,
    });
    expect(updated.mode).toBe('tor');
    const afterUpdateSnap = await api.app.getSnapshot();
    expect(afterUpdateSnap.settings.tunnel).toEqual({
      mode: 'tor',
      autoConnectOnStart: true,
      dpiSplitSni: false,
      dpiChunkSize: 32,
      blockLanInTor: false,
      torEphemeralPrivate: true,
      torExitCountry: '',
      customProxyUrl: '',
      torBridges: [],
    });

    await api.tunnel.updateConfig({ dpiChunkSize: 0, torExitCountry: 'ca' });
    expect((await api.app.getSnapshot()).settings.tunnel?.dpiChunkSize).toBe(1);
    expect((await api.app.getSnapshot()).settings.tunnel?.torExitCountry).toBe('CA');

    // Switch to Custom Proxy mode (errors when unconfigured, connects + redacts creds when configured)
    const unconfProxy = await api.tunnel.setMode('proxy');
    expect(unconfProxy.mode).toBe('proxy');
    expect(unconfProxy.state).toBe('error');
    expect((await api.tunnel.testConnection()).ok).toBe(false);

    const confProxy = await api.tunnel.updateConfig({
      customProxyUrl: 'socks5://alice:secret@proxy.example:1080',
    });
    expect(confProxy.state).toBe('connected');
    expect(confProxy.customProxyDisplay).toBe('socks5://proxy.example:1080');
    expect(confProxy.customProxyDisplay).not.toContain('secret');
    expect((await api.tunnel.testConnection()).ok).toBe(true);

    // Switch back to Off
    const off = await api.tunnel.setMode('off');
    expect(off.mode).toBe('off');
    expect(off.state).toBe('off');
    expect(off.proxyPort).toBe(0);
    expect(await api.tunnel.newTorCircuit()).toEqual({ ok: false });

    unsub();
    expect(events.map((e) => e.mode)).toEqual([
      'doh',
      'fast-dpi',
      'tor',
      'tor',
      'tor',
      'tor',
      'proxy',
      'proxy',
      'off',
    ]);
  });

  it('wires native Rust IPC tunnel channels and tunnelStatusChanged events cleanly', async () => {
    const posted: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const mockWin: MockNativeWindow = {};
    const api = createNativeRustAPI(
      {
        postMessage(raw: string) {
          const msg = JSON.parse(raw) as { id: string; channel: string; args: unknown[] };
          posted.push(msg);
          queueMicrotask(() => {
            if (msg.channel === IPC_INVOKE.TUNNEL_NEW_TOR_CIRCUIT) {
              mockWin.__aetherResolve?.(msg.id, true, { ok: true });
            } else if (msg.channel === IPC_INVOKE.TUNNEL_TEST_CONNECTION) {
              mockWin.__aetherResolve?.(msg.id, true, {
                ok: true,
                mode: 'fast-dpi',
                latencyMs: 18,
                dohOk: true,
                message: 'Healthy',
              });
            } else {
              mockWin.__aetherResolve?.(msg.id, true, {
                ...DEFAULT_TUNNEL_STATUS,
                mode: 'fast-dpi',
                state: 'connected',
                proxyPort: 50001,
              });
            }
          });
        },
      },
      mockWin as unknown as Parameters<typeof createNativeRustAPI>[1]
    );

    const received: TunnelStatus[] = [];
    const unsub = api.on.tunnelStatusChanged((s) => received.push(s));

    await api.tunnel.getStatus();
    await api.tunnel.setMode('fast-dpi');
    await api.tunnel.updateConfig({ dpiChunkSize: 4 });
    const circuit = await api.tunnel.newTorCircuit();
    const test = await api.tunnel.testConnection();

    expect(circuit).toEqual({ ok: true });
    expect(test.ok).toBe(true);
    expect(test.latencyMs).toBe(18);
    expect(posted.map((p) => p.channel)).toEqual([
      IPC_INVOKE.TUNNEL_GET_STATUS,
      IPC_INVOKE.TUNNEL_SET_MODE,
      IPC_INVOKE.TUNNEL_UPDATE_CONFIG,
      IPC_INVOKE.TUNNEL_NEW_TOR_CIRCUIT,
      IPC_INVOKE.TUNNEL_TEST_CONNECTION,
    ]);
    expect(posted[1]!.args).toEqual(['fast-dpi']);
    expect(posted[2]!.args).toEqual([{ dpiChunkSize: 4 }]);

    mockWin.__aetherEmit?.(IPC_EVENTS.TUNNEL_STATUS_CHANGED, {
      ...DEFAULT_TUNNEL_STATUS,
      mode: 'tor',
      state: 'connecting',
      torBootstrapPercent: 55,
    });
    expect(received).toHaveLength(1);
    expect(received[0]!.torBootstrapPercent).toBe(55);
    unsub();
  });
});

describe('Tunnel Store, TunnelPopover, Toolbar & PrivacySettings UI', () => {
  let restoreNavigator: (() => void) | null = null;

  beforeEach(async () => {
    restoreNavigator = pinNavigatorLanguage('tr-TR');
    resetLocaleCache();
    await loadLocale('tr');
  });

  afterEach(() => {
    restoreNavigator?.();
    restoreNavigator = null;
    resetAetherAPICache();
    resetLocaleCache();
  });

  it('throws outside BrowserProvider and exposes useTunnel() inside BrowserProvider', () => {
    function OutsideProbe() {
      useTunnel();
      return null;
    }
    expect(() => renderToStaticMarkup(React.createElement(OutsideProbe))).toThrow(
      'useTunnel must be used inside BrowserProvider'
    );

    function InsideProbe() {
      const t = useTunnel();
      return React.createElement('div', {
        'data-mode': t.tunnelStatus.mode,
        'data-chunk': String(t.tunnelConfig.dpiChunkSize),
        'data-has-fns': String(
          typeof t.setTunnelMode === 'function' &&
            typeof t.quickToggleTunnel === 'function' &&
            typeof t.updateTunnelConfig === 'function' &&
            typeof t.newTorCircuit === 'function' &&
            typeof t.testTunnelConnection === 'function'
        ),
      });
    }

    const html = renderToStaticMarkup(
      React.createElement(BrowserProvider, null, React.createElement(InsideProbe))
    );
    expect(html).toContain('data-mode="off"');
    expect(html).toContain('data-chunk="2"');
    expect(html).toContain('data-has-fns="true"');
  });

  it('renders TunnelPopover with data-aether-cutout="true", power toggle, 3 mode cards, DoH selector, and test results', () => {
    function PopoverHarness({
      status,
      config = DEFAULT_TUNNEL_CONFIG,
      testResult = null,
      open = true,
    }: {
      status: TunnelStatus;
      config?: TunnelConfig;
      testResult?: TunnelTestResult | null;
      open?: boolean;
    }) {
      const overlay: OverlayCoreContextValue = useOverlayCore();
      const customOverlay: OverlayContextValue = {
        ...overlay,
        lastScreenshot: null,
        setLastScreenshot: () => {},
        passwordPrompt: null,
        setPasswordPrompt: () => {},
        autofillState: null,
        setAutofillState: () => {},
        activePopover: open ? 'tunnel' : 'none',
      };
      const tunnelCtx: TunnelContextValue = {
        tunnelStatus: status,
        tunnelConfig: config,
        tunnelTesting: false,
        lastTestResult: testResult,
        setTunnelMode: async () => status,
        quickToggleTunnel: async () => status,
        updateTunnelConfig: async () => status,
        newTorCircuit: async () => true,
        testTunnelConnection: async () => testResult,
      };
      return React.createElement(
        OverlayContext.Provider,
        { value: customOverlay },
        React.createElement(
          TunnelContext.Provider,
          { value: tunnelCtx },
          React.createElement(TunnelPopover)
        )
      );
    }

    // Closed state renders empty
    const closedHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(PopoverHarness, { status: DEFAULT_TUNNEL_STATUS, open: false })
        )
      )
    );
    expect(closedHtml).toBe('');

    // Fast DPI + test result state
    const fastHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(PopoverHarness, {
            status: {
              ...DEFAULT_TUNNEL_STATUS,
              mode: 'fast-dpi',
              state: 'connected',
              proxyPort: 49152,
              dohProvider: 'cloudflare',
            },
            testResult: {
              ok: true,
              mode: 'fast-dpi',
              latencyMs: 37,
              dohOk: true,
              message: 'Fast DPI + Bootstrapped DoH healthy',
            },
          })
        )
      )
    );

    expect(fastHtml).toContain('data-aether-cutout="true"');
    expect(fastHtml).toContain('role="dialog"');
    expect(fastHtml).toContain('role="switch"');
    expect(fastHtml).toContain('aria-checked="true"');
    expect(fastHtml).toContain('role="radiogroup"');
    // All 5 mode cards + DoH quick providers (rendered in default synchronous 'tr' locale)
    expect(fastHtml).toContain('Kapalı (Doğrudan)');
    expect(fastHtml).toContain('Güvenli DNS (DoH)');
    expect(fastHtml).toContain('Hızlı Erişim (DoH + DPI)');
    expect(fastHtml).toContain('Özel Proxy / VPN (SOCKS5 / HTTP)');
    expect(fastHtml).toContain('Tam Gizlilik (Tor)');
    expect(fastHtml).toContain('Önerilen');
    expect(fastHtml).toContain('value="cloudflare"');
    expect(fastHtml).toContain('value="quad9"');
    expect(fastHtml).toContain('value="google"');
    expect(fastHtml).toContain('value="mullvad"');
    expect(fastHtml).toContain('value="nextdns"');
    expect(fastHtml).toContain('value="adguard"');
    // Test result & trust strip
    expect(fastHtml).toContain('37 ms');
    expect(fastHtml).toContain('DoH Tamam');
    expect(fastHtml).toContain('Fast DPI + Bootstrapped DoH healthy');
    expect(fastHtml).toContain('127.0.0.1 Yerel');
    expect(fastHtml).toMatch(/Yönetici (?:Yetkisi )?Gerekmez/);
    expect(fastHtml).toContain('Güvenli Kesinti (Tor)');

    // Tor bootstrapping state renders progressbar + New Tor Circuit button
    const torHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(PopoverHarness, {
            status: {
              ...DEFAULT_TUNNEL_STATUS,
              mode: 'tor',
              state: 'connecting',
              proxyPort: 49152,
              torBootstrapPercent: 64,
              torStatusText: 'Bootstrapping Tor (64%)',
            },
          })
        )
      )
    );
    expect(torHtml).toContain('role="progressbar"');
    expect(torHtml).toContain('aria-valuenow="64"');
    expect(torHtml).toContain('64%');
    expect(torHtml).toContain('Bootstrapping Tor (64%)');
    expect(torHtml).toContain('Yeni Tor Devresi');
    // Advanced Tor settings (including Tor Exit Country) are tucked inside the collapsible disclosure
    expect(torHtml).toContain('Gelişmiş Tor Ayarları');
    expect(torHtml).not.toContain('Tor Çıkış Ülkesi');

    const proxyHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(PopoverHarness, {
            status: {
              ...DEFAULT_TUNNEL_STATUS,
              mode: 'proxy',
              state: 'connected',
              proxyPort: 49152,
              customProxyDisplay: 'socks5://edge.example:1080',
            },
            config: {
              ...DEFAULT_TUNNEL_CONFIG,
              mode: 'proxy',
              customProxyUrl: 'socks5://edge.example:1080',
            },
          })
        )
      )
    );
    expect(proxyHtml).toContain('SOCKS5 / HTTP(S) Proxy Adresi');
    expect(proxyHtml).toContain('socks5://edge.example:1080');

    // Error state renders error message cleanly without raw HTML injection
    const errHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(
          I18nProvider,
          null,
          React.createElement(PopoverHarness, {
            status: {
              ...DEFAULT_TUNNEL_STATUS,
              mode: 'tor',
              state: 'error',
              lastError: 'Tor unreachable <script>alert(1)</script>',
            },
          })
        )
      )
    );
    expect(errHtml).not.toContain('<script>alert(1)</script>');
    expect(errHtml).toContain('&lt;script&gt;alert(1)&lt;/script&gt;');
  });

  it('renders Toolbar TunnelStatusButton across off, fast-dpi, tor-connecting, and error states, and PrivacySecuritySection tunnel card', () => {
    function ToolbarHarness({
      status,
      ecoReducedMotion = true,
    }: {
      status: TunnelStatus;
      ecoReducedMotion?: boolean;
    }) {
      const tunnelCtx: TunnelContextValue = {
        tunnelStatus: status,
        tunnelConfig: DEFAULT_TUNNEL_CONFIG,
        tunnelTesting: false,
        lastTestResult: null,
        setTunnelMode: async () => status,
        quickToggleTunnel: async () => status,
        updateTunnelConfig: async () => status,
        newTorCircuit: async () => true,
        testTunnelConnection: async () => null,
      };
      const baseSettings = useSettingsCore();
      const settingsCtx = {
        ...baseSettings,
        hydrated: true,
        settings: {
          ...baseSettings.settings,
          language: 'tr',
          eco: {
            ...baseSettings.settings.eco,
            mode: ecoReducedMotion ? ('ultra-eco' as const) : ('balanced' as const),
          },
        },
      };
      return React.createElement(
        SettingsCoreContext.Provider,
        { value: settingsCtx },
        React.createElement(
          TunnelContext.Provider,
          { value: tunnelCtx },
          React.createElement(Toolbar)
        )
      );
    }

    const renderToolbar = (status: TunnelStatus, ecoReducedMotion = true) =>
      renderToStaticMarkup(
        React.createElement(
          BrowserProvider,
          null,
          React.createElement(
            I18nProvider,
            null,
            React.createElement(ToolbarHarness, { status, ecoReducedMotion })
          )
        )
      );

    // Progressive disclosure: Tunnel button is hidden in Toolbar while mode === 'off'
    const offToolbar = renderToolbar(DEFAULT_TUNNEL_STATUS);
    expect(offToolbar).not.toContain('aria-label="Aether Tüneli"');

    const dohToolbar = renderToolbar({
      ...DEFAULT_TUNNEL_STATUS,
      mode: 'doh',
      state: 'connected',
      proxyPort: 49152,
    });
    expect(dohToolbar).toContain('DoH');
    expect(dohToolbar).toMatch(/border-status-info-border|border-\[var\(--aether-info-border\)\]/);

    const fastToolbar = renderToolbar({
      ...DEFAULT_TUNNEL_STATUS,
      mode: 'fast-dpi',
      state: 'connected',
      proxyPort: 49152,
    });
    expect(fastToolbar).toContain('Hızlı Tünel');
    expect(fastToolbar).toMatch(/border-status-success-border|border-\[var\(--aether-success-border\)\]/);

    const proxyToolbar = renderToolbar({
      ...DEFAULT_TUNNEL_STATUS,
      mode: 'proxy',
      state: 'connected',
      proxyPort: 49152,
      customProxyDisplay: 'socks5://edge.example:1080',
    });
    expect(proxyToolbar).toContain('>Proxy<');
    expect(proxyToolbar).toMatch(/border-status-warning-border|border-\[var\(--aether-warning-border\)\]/);

    const torConnectingEcoToolbar = renderToolbar(
      {
        ...DEFAULT_TUNNEL_STATUS,
        mode: 'tor',
        state: 'connecting',
        torBootstrapPercent: 42,
      },
      true
    );
    expect(torConnectingEcoToolbar).toContain('Tor %42');
    expect(torConnectingEcoToolbar).not.toContain('animate-pulse');

    const torConnectingToolbar = renderToolbar(
      {
        ...DEFAULT_TUNNEL_STATUS,
        mode: 'tor',
        state: 'connecting',
        torBootstrapPercent: 42,
      },
      false
    );
    expect(torConnectingToolbar).toContain('Tor %42');
    expect(torConnectingToolbar).toContain('animate-pulse');

    const errToolbar = renderToolbar({
      ...DEFAULT_TUNNEL_STATUS,
      mode: 'tor',
      state: 'error',
      lastError: 'Tor failed',
    });
    expect(errToolbar).toContain('>Hata<');
    expect(errToolbar).toContain('Aether Tüneli: Bağlantı Hatası');
    expect(errToolbar).toMatch(/border-status-danger-border|border-\[var\(--aether-danger-border\)\]/);

    function TurkishPrivacyHarness() {
      const baseSettings = useSettingsCore();
      return React.createElement(
        SettingsCoreContext.Provider,
        {
          value: {
            ...baseSettings,
            hydrated: true,
            settings: { ...baseSettings.settings, language: 'tr' },
          },
        },
        React.createElement(I18nProvider, null, React.createElement(PrivacySecuritySection))
      );
    }

    const privacyHtml = renderToStaticMarkup(
      React.createElement(BrowserProvider, null, React.createElement(TurkishPrivacyHarness))
    );
    expect(privacyHtml).toContain('Aether Tüneli');
    expect(privacyHtml).toContain('Tarayıcı açılışında otomatik bağlan');
    expect(privacyHtml).toContain('TLS ClientHello SNI Kayıt Bölme');
    expect(privacyHtml).toContain('Tor modunda yerel ağ ve geri döngüyü engelle (SSRF Koruması)');
  });
});

describe('Static Security Invariants (Rust Tunnel Engine, WebView2 Args, Frontend)', () => {
  it('enforces loopback-only binding, strict TLS, Tor fail-closed 503, and zero sensitive logging in crates/aether-tunnel', () => {
    const rustFiles = listFilesRecursive(TUNNEL_SRC_DIR, '.rs');
    expect(rustFiles.length).toBeGreaterThanOrEqual(6);

    const prodByFile = new Map<string, string>();
    for (const file of rustFiles) {
      const rel = path.relative(REPO_ROOT, file).replace(/\\/g, '/');
      const raw = fs.readFileSync(file, 'utf8');
      prodByFile.set(rel, stripTestModuleAndComments(raw));
    }

    for (const [rel, prod] of prodByFile) {
      // Never bind 0.0.0.0 in production code
      expect(prod, `${rel} must never reference 0.0.0.0`).not.toContain('0.0.0.0');
      // Never disable TLS cert validation or install custom insecure verifier
      expect(prod, `${rel} must never disable cert validation`).not.toContain(
        'danger_accept_invalid'
      );
      expect(prod, `${rel} must never define custom ServerCertVerifier`).not.toContain(
        'ServerCertVerifier'
      );
      // Never log visited URLs, hostnames, or credentials
      expect(prod, `${rel} must not use println!/eprintln!/dbg!`).not.toMatch(
        /\b(println|eprintln|dbg)!/
      );
      expect(prod, `${rel} must not emit tracing/log macros`).not.toMatch(
        /\b(tracing|log)::(info|debug|trace|warn|error)!/
      );
    }

    const joinTunnelProd = (modName: string) =>
      Array.from(prodByFile.entries())
        .filter(
          ([rel]) =>
            rel === `crates/aether-tunnel/src/${modName}.rs` ||
            rel.startsWith(`crates/aether-tunnel/src/${modName}/`)
        )
        .map(([, src]) => src)
        .join('\n');

    const proxySrc = joinTunnelProd('proxy');
    expect(proxySrc).toContain('bind_std_loopback_listener');
    expect(proxySrc).toContain('SocketAddr::from(([127, 0, 0, 1], port))');
    expect(proxySrc).toContain('SO_EXCLUSIVEADDRUSE');
    expect(proxySrc).toContain('Semaphore::new(MAX_CONCURRENT_CONNECTIONS)');
    expect(proxySrc).toContain('MAX_HEADER_BYTES');
    expect(proxySrc).toContain('503');
    expect(proxySrc).toContain('Service Unavailable');
    expect(proxySrc).toContain('403');
    expect(proxySrc).toContain('431');
    expect(proxySrc).toContain('writer.flush().await');
    expect(proxySrc).toContain('bump_mode_epoch');
    expect(proxySrc).toContain('subscribe_circuit_epoch');
    expect(proxySrc).toContain('connect_ips_happy_eyeballs');

    const dohSrc = joinTunnelProd('doh');
    expect(dohSrc).toContain('webpki_roots::TLS_SERVER_ROOTS');
    expect(dohSrc).toContain('with_root_certificates');
    expect(dohSrc).toContain('dns.google');
    expect(dohSrc).toContain('InFlightGuard');
    expect(dohSrc).toContain('provider_generation');

    const secSrc = joinTunnelProd('security');
    expect(secSrc).toContain('MAX_CONCURRENT_CONNECTIONS: usize = 512');
    expect(secSrc).toContain('MAX_HEADER_BYTES: usize = 16 * 1024');
    expect(secSrc).toContain('parsed.scheme() != "https"');
    expect(secSrc).toContain('"tor-state"');
    expect(secSrc).toContain('"tor-cache"');

    const torSrc = joinTunnelProd('tor');
    expect(torSrc).toContain('allow_local_addrs(false)');
    expect(torSrc).toContain('allow_resolving_local_addrs(false)');
    expect(torSrc).toContain('client.connect_with_prefs((host, port)');
    expect(torSrc).toContain('circuit_epoch_tx');
  });

  it('enforces strict WebView2 proxy bypass list (<-loopback> routes loopback through Tor/Tunnel) and ECH feature flag', () => {
    const themeEcoPath = path.join(REPO_ROOT, 'crates/aether-app/src/webview2_hooks/theme_eco.rs');
    const prod = stripTestModuleAndComments(readProdSourceOrDir(themeEcoPath));
    expect(prod).toContain('--proxy-server=http://127.0.0.1:{proxy_port}');
    expect(prod).toContain(
      '--proxy-bypass-list=aether-chrome.localhost;<-loopback>'
    );
    expect(prod).not.toContain('127.0.0.1;[::1]');
    expect(prod).toContain('EncryptedClientHello');
  });

  it('enforces frontend security invariants and data-aether-cutout on TunnelPopover', () => {
    const tunnelFiles = [
      'src/renderer/src/components/popovers/TunnelPopover.tsx',
      'src/renderer/src/components/Toolbar.tsx',
      'src/renderer/src/components/settings/PrivacySecuritySection.tsx',
      'src/renderer/src/store/auxiliaryProviders.tsx',
      'src/renderer/src/store/providers/TunnelProvider.tsx',
    ];

    for (const rel of tunnelFiles) {
      const content = fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');
      expect(content, `${rel} must not use dangerouslySetInnerHTML`).not.toContain(
        'dangerouslySetInnerHTML'
      );
      expect(content, `${rel} must not assign innerHTML`).not.toContain('innerHTML');
      expect(content, `${rel} must not call alert/confirm/prompt`).not.toMatch(
        /\b(alert|confirm|prompt)\(/
      );
      expect(content, `${rel} must not log to console.log`).not.toContain('console.log(');
    }

    const popoverSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'src/renderer/src/components/popovers/TunnelPopover.tsx'),
      'utf8'
    );
    expect(popoverSrc).toContain('<AnchoredPopover');
    expect(popoverSrc).not.toContain('data-aether-cutout="true"');
    const anchoredSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'src/renderer/src/components/AnchoredPopover.tsx'),
      'utf8'
    );
    expect(anchoredSrc).toContain('data-aether-cutout="true"');
  });
});
