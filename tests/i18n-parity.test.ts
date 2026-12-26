import fs from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { detectBrowserLanguage } from '../src/shared/constants';
import {
  SUPPORTED_LANGUAGES,
  TRANSLATIONS,
  type LanguageCode,
} from './helpers/translations';

const LOCALES: LanguageCode[] = ['tr', 'en', 'de', 'fr', 'es', 'ar', 'he', 'fa'];

function extractPlaceholders(value: string): string[] {
  const matches = value.match(/\{[a-zA-Z0-9_]+\}/g) ?? [];
  return [...matches].sort();
}

describe('i18n 8-Locale Translation Parity', () => {
  it('supports all 8 required locales (tr, en, de, fr, es, ar, he, fa)', () => {
    expect(SUPPORTED_LANGUAGES.map((l) => l.code)).toEqual(LOCALES);
    for (const loc of LOCALES) {
      expect(TRANSLATIONS[loc]).toBeDefined();
    }
  });

  it('has 100% identical key sets across all 8 locales with zero missing or extra keys', () => {
    const enKeys = Object.keys(TRANSLATIONS.en).sort();
    expect(enKeys.length).toBeGreaterThanOrEqual(500);

    for (const loc of LOCALES) {
      const locKeys = Object.keys(TRANSLATIONS[loc]).sort();
      const missing = enKeys.filter((k) => !(k in TRANSLATIONS[loc]));
      const extra = locKeys.filter((k) => !(k in TRANSLATIONS.en));
      expect(missing, `Missing keys in ${loc}`).toEqual([]);
      expect(extra, `Extra keys in ${loc}`).toEqual([]);
    }
  });

  it('has non-empty translations and matching interpolation placeholders across all 8 locales', () => {
    for (const key of Object.keys(TRANSLATIONS.en)) {
      const enVal = TRANSLATIONS.en[key] ?? '';
      const expectedVars = extractPlaceholders(enVal);
      for (const loc of LOCALES) {
        const val = TRANSLATIONS[loc][key] ?? '';
        expect(typeof TRANSLATIONS[loc][key], `${loc}.${key} should be string`).toBe('string');
        expect(val.trim().length, `${loc}.${key} should be non-empty`).toBeGreaterThan(0);
        expect(extractPlaceholders(val), `Placeholder mismatch for ${loc}.${key}`).toEqual(
          expectedVars
        );
      }
    }
  });

  it('includes all required Wave 1/2 feature namespaces', () => {
    const requiredSampleKeys = [
      'limiter.title',
      'limiter.cpuCap',
      'limiter.ramCap',
      'shield.siteOverrideTitle',
      'shield.blockCookieBanners',
      'panic.button',
      'doh.title',
      'containers.isolatedBadge',
      'importer.title',
      'screenshot.fullPage',
      'media.title',
      'vault.totpCode',
      'vault.healthTitle',
      'ai.summarizePage',
      'sidebarApps.title',
      'islands.autoGroup',
      'gestures.enable',
      'crash.restoreBtn',
    ];
    for (const key of requiredSampleKeys) {
      for (const loc of LOCALES) {
        expect(TRANSLATIONS[loc][key], `Expected ${loc}.${key}`).toBeTruthy();
      }
    }
  });

  it('includes all 19 private.* keys across all 8 locales with matching placeholders', () => {
    const privateKeys = [
      'private.badge',
      'private.newWindow',
      'private.newPrivateTab',
      'private.closePrivateSession',
      'private.tabsCount',
      'private.sessionDesc',
      'private.ntpTitle',
      'private.ntpSubtitle',
      'private.wontSaveTitle',
      'private.wontSaveHistory',
      'private.wontSaveCookies',
      'private.wontSaveForms',
      'private.wontSaveAi',
      'private.stillVisibleTitle',
      'private.visibleSites',
      'private.visibleNetwork',
      'private.visibleIsp',
      'private.torHint',
      'private.openTunnel',
    ];

    for (const key of privateKeys) {
      const enVal = TRANSLATIONS.en[key] ?? '';
      const expectedVars = extractPlaceholders(enVal);
      for (const loc of LOCALES) {
        const val = TRANSLATIONS[loc][key] ?? '';
        expect(val.trim().length, `Expected non-empty ${loc}.${key}`).toBeGreaterThan(0);
        expect(extractPlaceholders(val), `Placeholder mismatch for ${loc}.${key}`).toEqual(
          expectedVars
        );
      }
    }
    for (const loc of LOCALES) {
      expect(TRANSLATIONS[loc]['private.tabsCount']).toContain('{count}');
    }
  });

  it('ensures every static t/tr/trFallback/tl("...") key referenced across src/renderer/src exists in all 8 locales', () => {
    const srcRoot = path.resolve(__dirname, '../src/renderer/src');
    const files: string[] = [];
    const walk = (dir: string) => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          if (entry.name === 'i18n') continue;
          walk(full);
        } else if (entry.isFile() && /\.(ts|tsx)$/.test(entry.name)) {
          files.push(full);
        }
      }
    };
    walk(srcRoot);

    const keyPattern =
      /\b(?:t|tr|trFallback|tl)\(\s*(?:t\s*,\s*)?['"]([a-zA-Z][a-zA-Z0-9_]*\.[a-zA-Z0-9_.-]+)['"]/g;
    const missing: Array<{ file: string; key: string }> = [];

    for (const file of files) {
      const content = fs.readFileSync(file, 'utf8');
      for (const match of content.matchAll(keyPattern)) {
        const key = match[1];
        if (!key || !(key in TRANSLATIONS.en)) {
          missing.push({
            file: path.relative(path.resolve(__dirname, '..'), file).replace(/\\/g, '/'),
            key: key ?? '',
          });
        }
      }
    }

    expect(missing).toEqual([]);
  });

  it('includes all 46 Wave 3 onboarding, vault, security audit, sync scope, perf, translate, and tunnel keys across all 8 locales', () => {
    const wave3Keys = [
      'onboarding.stepCounter',
      'onboarding.welcomeTitle',
      'onboarding.welcomeSubtitle',
      'onboarding.languageLabel',
      'onboarding.themeLabel',
      'onboarding.layoutTitle',
      'onboarding.layoutSubtitle',
      'onboarding.layoutIsland',
      'onboarding.layoutIslandDesc',
      'onboarding.layoutSpatial',
      'onboarding.layoutSpatialDesc',
      'onboarding.layoutClassic',
      'onboarding.layoutClassicDesc',
      'onboarding.importTitle',
      'onboarding.importSubtitle',
      'onboarding.importNow',
      'onboarding.importing',
      'onboarding.importDone',
      'onboarding.skip',
      'onboarding.back',
      'onboarding.next',
      'onboarding.finish',
      'vault.helloUnlockBtn',
      'vault.helloUnlocking',
      'vault.helloHardwareBadge',
      'vault.helloDpapiBadge',
      'settings.smartscreenLabel',
      'settings.smartscreenDesc',
      'settings.strictTrackingLabel',
      'settings.strictTrackingDesc',
      'settings.strictOriginIsolationLabel',
      'settings.strictOriginIsolationDesc',
      'settings.auditEd25519',
      'settings.auditAuthenticode',
      'settings.auditHelloHardware',
      'settings.auditConfigured',
      'settings.auditUnconfigured',
      'settings.auditUnsigned',
      'sync.scopeHistory',
      'sync.scopeOpenTabs',
      'sync.scopeVault',
      'perf.gpuProcessCpu',
      'perf.estRamSaved',
      'translate.externalDisclosure',
      'tunnel.torNotice',
      'tunnel.torOnionUnsupported',
    ];

    for (const key of wave3Keys) {
      const enVal = TRANSLATIONS.en[key] ?? '';
      const expectedVars = extractPlaceholders(enVal);
      for (const loc of LOCALES) {
        const val = TRANSLATIONS[loc][key] ?? '';
        expect(val.trim().length, `Expected non-empty ${loc}.${key}`).toBeGreaterThan(0);
        expect(extractPlaceholders(val), `Placeholder mismatch for ${loc}.${key}`).toEqual(
          expectedVars
        );
      }
    }
  });

  it('includes all remediation shared-contract UX/i18n keys and cleans leaked tokens/jargon', () => {
    const contractKeys = [
      'shield.offShort',
      'tabs.noIdleTabsToSleep',
      'tabs.sleepingCount',
      'islands.ungroupAction',
      'islands.convertToGroup',
      'nav.openMenu',
      'nav.toggleSidebar',
      'quickLinks.edit',
      'quickLinks.moveLeft',
      'quickLinks.moveRight',
      'settings.tabsNavigation',
      'settings.tabsNavigationDesc',
      'onboarding.recommendedForPersona',
      'onboarding.layoutPersonaHint',
    ];

    for (const key of contractKeys) {
      const enVal = TRANSLATIONS.en[key] ?? '';
      const expectedVars = extractPlaceholders(enVal);
      for (const loc of LOCALES) {
        const val = TRANSLATIONS[loc][key] ?? '';
        expect(val.trim().length, `Expected non-empty ${loc}.${key}`).toBeGreaterThan(0);
        expect(extractPlaceholders(val), `Placeholder mismatch for ${loc}.${key}`).toEqual(
          expectedVars
        );
      }
    }

    // Verify no leaked internal enum/camelCase tokens, hardcoded px sizes, or platform-specific hints
    for (const loc of LOCALES) {
      const dict = TRANSLATIONS[loc];
      expect(dict['tasks.checkpointBannerTitle']).not.toContain('PausedForCheckpoint');
      expect(dict['vault.pkSignCount']).not.toMatch(/\b(?:imzaSayısı|signCount)\b/);
      expect(dict['shell.islandDesc']).not.toMatch(/48\s*px/i);
      expect(dict['sidebarPanel.resizeHint']).not.toMatch(/260[–-]640\s*px/i);
      expect(dict['compact.autoHideSidebar']).not.toMatch(/\(0px\)/i);
      expect(dict['tunnel.exitCountryHint']).not.toContain('Kick');
      expect(dict['tunnel.customProxyHint']).not.toContain('Kick');
      expect(dict['tunnel.torCloudflareHint']).not.toContain('Kick');
      expect(dict['tunnel.fastDpiShort']).not.toContain('DPI');
    }

    // Verify Turkish glossary consistency
    const tr = TRANSLATIONS.tr;
    expect(tr['pilot.postureAssist']).toContain('Yardımcı');
    expect(tr['skills.postureAssist']).toBe('Yardımcı');
    expect(tr['ai.postureAssist']).toBe('Yardımcı');
    expect(tr['ai.switchToAssist']).toContain('Yardımcı');
    expect(tr['boost.reset']).toBe('Site Özelleştirmeyi Sıfırla');
    expect(tr['boost.generateAi']).toBe('AI ile Site Özelleştirme Oluştur');
    expect(tr['glance.close']).toBe('Hızlı Önizlemeyi Kapat');
    expect(tr['glance.openInSplit']).toBe('Bölünmüş Görünümde Aç');
    expect(tr['shell.spatialDesc']).not.toContain('Alt çalışma alanı');
    expect(tr['shield.blockedShort']).not.toBe('eng.');
  });
});

describe('detectBrowserLanguage OS locale mapping', () => {
  const origNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');

  afterEach(() => {
    if (origNavigator) {
      Object.defineProperty(globalThis, 'navigator', origNavigator);
    }
  });

  function withNavigatorLanguage(lang: string | undefined, fn: () => void) {
    Object.defineProperty(globalThis, 'navigator', {
      value: lang === undefined ? undefined : { language: lang },
      configurable: true,
    });
    fn();
  }

  it('maps supported locale prefixes and defaults to en for unknown or missing locales', () => {
    withNavigatorLanguage('tr-TR', () => expect(detectBrowserLanguage()).toBe('tr'));
    withNavigatorLanguage('de-AT', () => expect(detectBrowserLanguage()).toBe('de'));
    withNavigatorLanguage('fr-CA', () => expect(detectBrowserLanguage()).toBe('fr'));
    withNavigatorLanguage('es-MX', () => expect(detectBrowserLanguage()).toBe('es'));
    withNavigatorLanguage('ar-SA', () => expect(detectBrowserLanguage()).toBe('ar'));
    withNavigatorLanguage('he-IL', () => expect(detectBrowserLanguage()).toBe('he'));
    withNavigatorLanguage('iw-IL', () => expect(detectBrowserLanguage()).toBe('he'));
    withNavigatorLanguage('fa-IR', () => expect(detectBrowserLanguage()).toBe('fa'));
    withNavigatorLanguage('en-GB', () => expect(detectBrowserLanguage()).toBe('en'));
    withNavigatorLanguage('ja-JP', () => expect(detectBrowserLanguage()).toBe('en'));
    withNavigatorLanguage('', () => expect(detectBrowserLanguage()).toBe('en'));
    withNavigatorLanguage(undefined, () => expect(detectBrowserLanguage()).toBe('en'));
  });
});
