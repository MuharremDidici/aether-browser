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
import { resetAetherAPICache } from '../src/renderer/src/services/aetherClient';

describe('I18nProvider & useI18n (lazy locale loading)', () => {
  const origStorage = globalThis.localStorage;

  beforeEach(() => {
    resetLocaleCache();
  });

  afterEach(() => {
    resetLocaleCache();
    resetAetherAPICache();
    Object.defineProperty(globalThis, 'localStorage', { value: origStorage, configurable: true });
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

  it('uses static English fallback synchronously before non-English locale loads and handles unknown keys', () => {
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

    const html = renderToStaticMarkup(
      React.createElement(
        BrowserProvider,
        null,
        React.createElement(I18nProvider, null, React.createElement(Probe))
      )
    );
    expect(html).toContain('data-lang="tr"');
    expect(html).toContain('data-locales="5"');
    expect(html).toContain('data-repeated="Restored 4 tabs"');
    expect(html).toContain('data-unknown="missing.key.7"');
  });

  it('lazily imports non-English locales on demand and caches them in memory', async () => {
    expect(getCachedLocale('en')).toBeDefined();
    expect(getCachedLocale('tr')).toBeUndefined();
    expect(getCachedLocale('de')).toBeUndefined();
    expect(getCachedLocale('fr')).toBeUndefined();
    expect(getCachedLocale('es')).toBeUndefined();

    const trDict = await loadLocale('tr');
    expect(trDict['fullscreen.exitHint']).toBeTruthy();
    expect(getCachedLocale('tr')).toBe(trDict);

    const deFirst = await loadLocale('de');
    const deSecond = await loadLocale('de');
    expect(deFirst).toBe(deSecond);

    await loadLocale('fr');
    await loadLocale('es');
    expect(getCachedLocale('fr')).toBeDefined();
    expect(getCachedLocale('es')).toBeDefined();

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
    expect(html).toContain('data-repeated="4');
  });

  it('replaces multiple identical placeholder occurrences in a single template', () => {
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
