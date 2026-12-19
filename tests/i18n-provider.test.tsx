import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { BrowserProvider } from '../src/renderer/src/store/useBrowserStore';
import {
  I18nProvider,
  getCachedLocale,
  loadLocale,
  resetLocaleCache,
  useI18n,
} from '../src/renderer/src/i18n';
import { translateCached } from '../src/renderer/src/i18n/localeCache';
import { resetAetherAPICache } from '../src/renderer/src/services/aetherClient';

describe('I18nProvider & useI18n (lazy locale loading)', () => {
  const origStorage = globalThis.localStorage;
  const origNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');

  beforeEach(() => {
    resetLocaleCache();
  });

  afterEach(() => {
    resetLocaleCache();
    resetAetherAPICache();
    Object.defineProperty(globalThis, 'localStorage', { value: origStorage, configurable: true });
    if (origNavigator) {
      Object.defineProperty(globalThis, 'navigator', origNavigator);
    }
  });

  it('throws outside I18nProvider', () => {
    function Probe() {
      useI18n();
      return null;
    }
    expect(() => renderToStaticMarkup(React.createElement(Probe))).toThrow(
      'useI18n must be used inside I18nProvider'
    );
  });

  it('falls back synchronously to key when unloaded and to English for unloaded tr/de/fr/es once en is loaded', async () => {
    function Probe() {
      const { lang, t, languages } = useI18n();
      const repeated = t('crash.restoredToast', { count: 4 });
      const unknown = t('missing.key.{n}', { n: 7 });
      return React.createElement('div', {
        'data-lang': lang,
        'data-locales': String(languages.length),
        'data-repeated': repeated,
        'data-unknown': unknown,
      });
    }

    expect(getCachedLocale('en')).toBeUndefined();
    expect(getCachedLocale('tr')).toBeUndefined();
    expect(translateCached('tr', 'crash.restoredToast', { count: 4 })).toBe('crash.restoredToast');

    await loadLocale('en');
    expect(getCachedLocale('en')).toBeDefined();
    expect(translateCached('tr', 'crash.restoredToast', { count: 4 })).toBe('Restored 4 tabs');

    Object.defineProperty(globalThis, 'navigator', {
      value: { language: 'ja-JP' },
      configurable: true,
    });

    const fallbackHtml = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(Probe))
      )
    );
    expect(fallbackHtml).toContain('data-lang="en"');
    expect(fallbackHtml).toContain('data-locales="8"');
    expect(fallbackHtml).toContain('data-repeated="Restored 4 tabs"');
    expect(fallbackHtml).toContain('data-unknown="missing.key.7"');

    // Unloaded lazy locale ('de') also falls back synchronously to English before loadLocale('de') completes
    expect(getCachedLocale('de')).toBeUndefined();
    expect(translateCached('de', 'crash.restoredToast', { count: 4 })).toBe('Restored 4 tabs');
  });

  it('lazily imports all 8 locales (en, tr, de, fr, es, ar, he, fa) on demand and caches them', async () => {
    expect(getCachedLocale('en')).toBeUndefined();
    expect(getCachedLocale('tr')).toBeUndefined();
    expect(getCachedLocale('de')).toBeUndefined();
    expect(getCachedLocale('fr')).toBeUndefined();
    expect(getCachedLocale('es')).toBeUndefined();
    expect(getCachedLocale('ar')).toBeUndefined();
    expect(getCachedLocale('he')).toBeUndefined();
    expect(getCachedLocale('fa')).toBeUndefined();

    const enDict = await loadLocale('en');
    expect(enDict['fullscreen.exitHint']).toBeTruthy();
    expect(getCachedLocale('en')).toBe(enDict);

    const trDict = await loadLocale('tr');
    expect(trDict['fullscreen.exitHint']).toBeTruthy();
    expect(getCachedLocale('tr')).toBe(trDict);

    const deFirst = await loadLocale('de');
    const deSecond = await loadLocale('de');
    expect(deFirst).toBe(deSecond);

    await loadLocale('fr');
    await loadLocale('es');
    await loadLocale('ar');
    await loadLocale('he');
    await loadLocale('fa');
    expect(getCachedLocale('fr')).toBeDefined();
    expect(getCachedLocale('es')).toBeDefined();
    expect(getCachedLocale('ar')).toBeDefined();
    expect(getCachedLocale('he')).toBeDefined();
    expect(getCachedLocale('fa')).toBeDefined();

    Object.defineProperty(globalThis, 'localStorage', {
      value: {
        getItem: (key: string) => (key === 'aether.language' ? 'tr' : null),
        setItem: () => {},
      },
      configurable: true,
    });

    function Probe() {
      const { t } = useI18n();
      return React.createElement('div', {
        'data-repeated': t('crash.restoredToast', { count: 4 }),
      });
    }

    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(Probe))
      )
    );
    expect(html).toContain('data-repeated="4 sekme geri yüklendi"');
  });

  it('replaces multiple identical placeholder occurrences in a single template', () => {
    Object.defineProperty(globalThis, 'localStorage', {
      value: {
        getItem: (key: string) => (key === 'aether.language' ? 'tr' : null),
        setItem: () => {},
      },
      configurable: true,
    });

    function Probe() {
      const { t } = useI18n();
      return React.createElement('span', null, t('{x} + {x} = 2*{x}', { x: 5 }));
    }

    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(Probe))
      )
    );
    expect(html).toContain('5 + 5 = 2*5');
  });
});
