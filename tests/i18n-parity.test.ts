import { describe, expect, it } from 'vitest';
import {
  SUPPORTED_LANGUAGES,
  TRANSLATIONS,
  type LanguageCode,
} from '../src/renderer/src/i18n/translations';

const LOCALES: LanguageCode[] = ['tr', 'en', 'de', 'fr', 'es'];

function extractPlaceholders(value: string): string[] {
  const matches = value.match(/\{[a-zA-Z0-9_]+\}/g) ?? [];
  return [...matches].sort();
}

describe('i18n 5-Locale Translation Parity', () => {
  it('supports all 5 required locales (tr, en, de, fr, es)', () => {
    expect(SUPPORTED_LANGUAGES.map((l) => l.code)).toEqual(LOCALES);
    for (const loc of LOCALES) {
      expect(TRANSLATIONS[loc]).toBeDefined();
    }
  });

  it('has 100% identical key sets across all 5 locales with zero missing or extra keys', () => {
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

  it('has non-empty translations and matching interpolation placeholders across all 5 locales', () => {
    for (const key of Object.keys(TRANSLATIONS.en)) {
      const expectedVars = extractPlaceholders(TRANSLATIONS.en[key]);
      for (const loc of LOCALES) {
        const val = TRANSLATIONS[loc][key];
        expect(typeof val, `${loc}.${key} should be string`).toBe('string');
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
});
