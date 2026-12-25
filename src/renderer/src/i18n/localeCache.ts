import { logIgnoredError } from '../utils/logIgnoredError';
import type { LanguageCode, TranslationDictionary } from './types';

const localeCache: Partial<Record<LanguageCode, TranslationDictionary>> = {};

const inFlight: Partial<Record<LanguageCode, Promise<TranslationDictionary>>> = {};

export function normalizeLang(raw?: unknown): LanguageCode {
  if (typeof raw === 'string') {
    const code = raw.trim().toLowerCase().slice(0, 2);
    if (
      code === 'tr' ||
      code === 'en' ||
      code === 'de' ||
      code === 'fr' ||
      code === 'es' ||
      code === 'ar' ||
      code === 'he' ||
      code === 'fa'
    ) {
      return code;
    }
    if (code === 'iw') return 'he';
  }
  return 'en';
}

export function getCachedLocale(code: LanguageCode): TranslationDictionary | undefined {
  return localeCache[code];
}

export function resetLocaleCache(): void {
  delete localeCache.tr;
  delete localeCache.en;
  delete localeCache.de;
  delete localeCache.fr;
  delete localeCache.es;
  delete localeCache.ar;
  delete localeCache.he;
  delete localeCache.fa;
  delete inFlight.tr;
  delete inFlight.en;
  delete inFlight.de;
  delete inFlight.fr;
  delete inFlight.es;
  delete inFlight.ar;
  delete inFlight.he;
  delete inFlight.fa;
}

async function importLocaleModule(code: LanguageCode): Promise<TranslationDictionary> {
  switch (code) {
    case 'tr': {
      const mod = await import('./locales/tr');
      return mod.default;
    }
    case 'en': {
      const mod = await import('./locales/en');
      return mod.default;
    }
    case 'de': {
      const mod = await import('./locales/de');
      return mod.default;
    }
    case 'fr': {
      const mod = await import('./locales/fr');
      return mod.default;
    }
    case 'es': {
      const mod = await import('./locales/es');
      return mod.default;
    }
    case 'ar': {
      const mod = await import('./locales/ar');
      return mod.default;
    }
    case 'he': {
      const mod = await import('./locales/he');
      return mod.default;
    }
    case 'fa': {
      const mod = await import('./locales/fa');
      return mod.default;
    }
  }
}

export async function loadLocale(code: LanguageCode): Promise<TranslationDictionary> {
  // Preload English fallback whenever starting in a non-English locale so missing keys never render raw.
  if (code !== 'en' && !localeCache.en && !inFlight.en) {
    const enPromise = importLocaleModule('en')
      .then((dict) => {
        localeCache.en = dict;
        delete inFlight.en;
        return dict;
      })
      .catch((err) => {
        delete inFlight.en;
        throw err;
      });
    inFlight.en = enPromise;
    void enPromise.catch((err) => {
      logIgnoredError('localeCache.preloadEn', err);
    });
  }

  const cached = localeCache[code];
  if (cached) return cached;

  const existingPromise = inFlight[code];
  if (existingPromise) return existingPromise;

  const promise = importLocaleModule(code)
    .then((dict) => {
      localeCache[code] = dict;
      delete inFlight[code];
      return dict;
    })
    .catch((err) => {
      delete inFlight[code];
      throw err;
    });

  inFlight[code] = promise;
  return promise;
}

export function translateCached(
  lang: LanguageCode,
  key: string,
  vars?: Record<string, string | number>
): string {
  const dict = localeCache[lang];
  const fallback = localeCache.en;
  const text = dict?.[key] ?? fallback?.[key] ?? key;
  if (!vars) return text;
  return text.replace(/\{([a-zA-Z0-9_]+)\}/g, (match, k: string) =>
    Object.prototype.hasOwnProperty.call(vars, k) ? String(vars[k]) : match
  );
}
